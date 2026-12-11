//! Smudging: a stroke that drags the picture under it along.
//!
//! The brush carries a patch of the picture over its stamp, taken up where the stroke starts, and
//! smears it on through the wet mix (see [`crate::wet`]): at the stamps of each pen sample the patch
//! mixes with the picture now under the last of them, keeping as much of itself as the stamp is wet
//! (0.8 of the strength, with the brush's wetness controls), in linear light; then the stamps mix
//! the patch into the layer a run of them at a time, as far as their shapes, their opacity and the
//! strength say. All in premultiplied values, so transparency is dragged as well as colour (a
//! smudge can thin paint out as well as spread it) and never makes colour out of nothing. On a
//! layer whose transparency is locked the alpha stays: each pixel's colour goes toward the carried
//! colour as far as the stamps mix and the carried paint covers.

use crate::brush::{BrushSettings, Dab};
use crate::geom::IRect;
use crate::paint::Look;
use crate::raster::Raster;
use crate::wet::WetMix;

/// A smudge stroke on one pixel layer.
#[derive(Clone, Debug)]
pub struct Smudge {
    look: Look,
    strength: f32,
    mix: WetMix,
    touched: IRect,
    /// The layer's transparency is locked.
    keep_alpha: bool,
}

impl Smudge {
    /// A smudge stroke with `brush`'s stamps at `strength` (0..1). Its stamps come from a stroke
    /// builder made [`smudging`](crate::brush::StrokeBuilder::smudging) at the same strength.
    pub fn new(brush: &BrushSettings, strength: f32) -> Smudge {
        Smudge {
            look: Look::of(brush),
            strength: if strength.is_finite() { strength.clamp(0.0, 1.0) } else { 1.0 },
            mix: WetMix::smudge(),
            touched: IRect::EMPTY,
            keep_alpha: false,
        }
    }

    /// The same smudge laying `tips` (a brush engine's pictures) in place of its brush's shape,
    /// each stamp the one it names.
    pub fn with_tips(mut self, tips: &'static [&'static crate::brush::textures::BrushTexture]) -> Smudge {
        self.look = self.look.with_tips(tips);
        self
    }

    /// The smudge on a layer whose transparency is locked: colours move, alpha stays.
    pub fn keeping_alpha(mut self) -> Smudge {
        self.keep_alpha = true;
        self
    }

    /// The same smudge, before any stamp, laying within `area` too (in the layer's own pixels,
    /// within its reach) besides its stroke area: see
    /// [`StrokePaint::also_within`](crate::paint::StrokePaint::also_within).
    pub fn also_within(mut self, area: IRect) -> Smudge {
        self.mix.also_within(area);
        self
    }

    /// Everything the stroke has changed so far.
    pub fn touched(&self) -> IRect {
        self.touched
    }

    /// Lays `dabs` (the stamps of one pen sample) on `target`; returns the pixels changed.
    pub fn add_dabs(&mut self, target: &mut Raster, dabs: &[Dab]) -> IRect {
        let changed = self.mix.lay(target, &self.look, dabs, self.strength, self.keep_alpha);
        self.touched = self.touched.union(changed);
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brush::stroke::{Colours, Sample};
    use crate::brush::{Dab, StrokeBuilder};
    use crate::colour::Rgba;

    fn picture(w: u32, h: u32, f: impl Fn(u32, u32) -> [u8; 4]) -> Raster {
        let mut r = Raster::new(w, h);
        let mut px = Vec::new();
        for y in 0..h {
            for x in 0..w {
                px.extend_from_slice(&f(x, y));
            }
        }
        r.paste(0, 0, w, h, &px);
        r
    }

    /// A smudge stroke along y = `y` from `from` to `to`, `size` across, at `strength`: a pen
    /// sample a pixel, each sample's stamps laid together (as a pen gives them).
    fn smudge(layer: &mut Raster, from: f32, to: f32, y: f32, size: f32, strength: f32) -> IRect {
        smudge_within(layer, (from, to, y), size, strength, IRect::EMPTY)
    }

    /// As [`smudge`], laying within `also` too.
    fn smudge_within(
        layer: &mut Raster,
        (from, to, y): (f32, f32, f32),
        size: f32,
        strength: f32,
        also: IRect,
    ) -> IRect {
        let mut b = BrushSettings::new_brush();
        b.smoothing = 0.0;
        let colours = Colours { primary: Rgba::BLACK, secondary: Rgba::WHITE };
        let mut builder = StrokeBuilder::new(&b, size, colours, 3).smudging(strength);
        let mut s = Smudge::new(&b, strength).also_within(also);
        let mut r = IRect::EMPTY;
        let steps = (to - from).abs().ceil().max(1.0) as usize;
        for i in 0..=steps {
            let x = from + (to - from) * i as f32 / steps as f32;
            let dabs = builder.add(Sample::new(x, y, 1.0));
            r = r.union(s.add_dabs(layer, &dabs));
        }
        r = r.union(s.add_dabs(layer, &builder.finish()));
        assert_eq!(s.touched(), r);
        r
    }

    /// A smudge drags colour past the canvas's edge and keeps it there, and drags what lies past
    /// it back onto the canvas.
    #[test]
    fn a_smudge_drags_colour_past_the_canvas_and_back() {
        // red on the left quarter, clear on the rest
        let mut layer = picture(80, 20, |x, _| if x < 20 { [255, 0, 0, 255] } else { [0; 4] });
        smudge(&mut layer, 10.0, -30.0, 10.0, 10.0, 1.0);
        let past = layer.pixel_at(-8, 10);
        assert!(past[3] > 40 && past[0] >= past[1], "{past:?}");
        assert!(layer.has_beyond());
        assert_eq!(layer.pixel_at(-8, -40), [0; 4]);
        // (kept a quarter of the canvas past its edge, 20 here, and cut there)
        assert!(layer.pixel_at(-19, 10)[3] > 0, "{:?}", layer.pixel_at(-19, 10));
        assert_eq!(layer.pixel_at(-21, 10), [0; 4]);
        // and back: what lies past the left edge carried onto the clear middle
        let mut back = Raster::new(80, 20);
        back.paste_past_canvas(-40, 0, 40, 20, &[255, 0, 0, 255].repeat(40 * 20));
        assert_eq!(back.pixel_at(-20, 10), [255, 0, 0, 255]);
        smudge(&mut back, -20.0, 20.0, 10.0, 10.0, 1.0);
        let on = back.pixel(6, 10);
        assert!(on[3] > 40 && on[0] >= on[1], "{on:?}");
    }

    /// On a layer moved 200 right of an 80 × 20 page, the page's stroke area lies at -220 to -100
    /// in its own pixels: a smudge laying within it too drags colour there, as far as its edge;
    /// without it, nothing past its own stroke area (20 past the canvas) changes.
    #[test]
    fn a_smudge_laying_within_the_pages_area_too_drags_colour_there() {
        let red = |layer: &mut Raster| layer.paste_past_canvas(-200, 0, 20, 20, &[255, 0, 0, 255].repeat(20 * 20));
        let mut moved = Raster::new(80, 20);
        red(&mut moved);
        smudge_within(&mut moved, (-190.0, -140.0, 10.0), 10.0, 1.0, IRect::new(-220, -5, -100, 25));
        let dragged = moved.pixel_at(-170, 10);
        assert!(dragged[3] > 40 && dragged[0] >= dragged[1], "{dragged:?}");
        let mut not = Raster::new(80, 20);
        red(&mut not);
        let before = not.clone();
        assert!(smudge(&mut not, -190.0, -140.0, 10.0, 10.0, 1.0).is_empty());
        assert_eq!(not, before);
    }

    #[test]
    fn a_smudge_drags_colour_along_the_stroke() {
        // red on the left half, clear on the right
        let mut layer = picture(80, 20, |x, _| if x < 40 { [255, 0, 0, 255] } else { [0; 4] });
        let r = smudge(&mut layer, 30.0, 60.0, 10.0, 10.0, 1.0);
        assert!(!r.is_empty());
        // red is carried past where it was
        let past = layer.pixel(44, 10);
        assert!(past[3] > 40 && past[0] >= past[1], "{past:?}");
        // the other way, the clear is dragged in and thins the red
        let mut back = picture(80, 20, |x, _| if x < 40 { [255, 0, 0, 255] } else { [0; 4] });
        smudge(&mut back, 60.0, 30.0, 10.0, 10.0, 1.0);
        assert!(back.pixel(37, 10)[3] < 255, "{:?}", back.pixel(37, 10));
        // nothing happens away from the stroke
        assert_eq!(layer.pixel(70, 1), [0; 4]);
    }

    #[test]
    fn less_strength_carries_the_colour_less_far() {
        let base = picture(120, 20, |x, _| if x < 30 { [0, 0, 255, 255] } else { [255, 255, 255, 255] });
        let blue_at = |strength: f32| {
            let mut layer = base.clone();
            smudge(&mut layer, 25.0, 100.0, 10.0, 12.0, strength);
            // how much blue reaches a little way along
            let p = layer.pixel(38, 10);
            i32::from(p[2]) - i32::from(p[0])
        };
        let (strong, weak) = (blue_at(1.0), blue_at(0.4));
        assert!(strong > weak, "{strong} vs {weak}");
        // no strength leaves the picture alone
        let mut layer = base.clone();
        smudge(&mut layer, 25.0, 100.0, 10.0, 12.0, 0.0);
        assert_eq!(layer, base);
    }

    #[test]
    fn a_locked_transparency_smears_colours_and_keeps_every_alpha() {
        // red, then blue, then clear along the row
        let base = picture(120, 20, |x, _| match x {
            0..40 => [255, 0, 0, 255],
            40..80 => [0, 0, 255, 255],
            _ => [0; 4],
        });
        let mut layer = base.clone();
        let mut b = BrushSettings::new_brush();
        b.smoothing = 0.0;
        let colours = Colours { primary: Rgba::BLACK, secondary: Rgba::WHITE };
        let mut builder = StrokeBuilder::new(&b, 10.0, colours, 3).smudging(1.0);
        let mut s = Smudge::new(&b, 1.0).keeping_alpha();
        let mut r = IRect::EMPTY;
        for x in 30..=110 {
            let dabs = builder.add(Sample::new(x as f32, 10.0, 1.0));
            r = r.union(s.add_dabs(&mut layer, &dabs));
        }
        assert!(!r.is_empty());
        // red is carried into the blue, which stays opaque; the clear stays clear
        let p = layer.pixel(45, 10);
        assert!(p[0] > 40 && p[3] == 255, "{p:?}");
        assert_eq!(layer.pixel(95, 10), [0; 4]);
        for x in 0..120 {
            assert_eq!(layer.pixel(x, 10)[3], base.pixel(x, 10)[3], "{x}");
        }
    }

    #[test]
    fn smudging_clear_over_clear_makes_no_tiles_and_odd_stamps_do_nothing() {
        let mut layer = Raster::new(200, 200);
        smudge(&mut layer, 10.0, 190.0, 100.0, 16.0, 1.0);
        assert!(layer.tile(1, 1).is_none());
        let mut s = Smudge::new(&BrushSettings::new_brush(), 1.0);
        assert!(s.add_dabs(&mut layer, &[Dab::round(f32::NAN, 5.0, 3.0)]).is_empty());
    }
}
