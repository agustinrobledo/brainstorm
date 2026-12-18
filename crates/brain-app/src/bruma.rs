//! The Bruma: what Claude writes arrives under a soft prismatic mist that
//! veils it. The colors drift while it covers the card, then it lifts from the
//! bottom up and leaves the card clear.
//!
//! GPUI has no backdrop blur, so the mist is opaque enough to veil the text
//! on its own. Its gradient has more stops than GPUI's two, so it is painted
//! as stacked bands, each a two-stop gradient.

use crate::style::{self, Colors, len, motion};
use brain_core::NodeKind;
use gpui::{Canvas, Corners, Hsla, Styled as _, canvas, fill, linear_color_stop, linear_gradient, px};
use std::time::Duration;

/// When the mist starts to lift, and how long the lift takes: it is clear when
/// the fresh mark ends.
const LIFT_START: Duration = Duration::from_millis(1100);
const LIFT: Duration = Duration::from_millis(1900);
/// How long the colors take to cross their gradient.
const DRIFT: Duration = Duration::from_millis(3400);
/// The soft edge above the front, in px at zoom 1.
const FEATHER: f32 = 56.0;
/// How strongly the mist shows when the user wants less motion.
const STILL_STRENGTH: f32 = 0.7;
/// The bands between the two corner bands.
const BANDS: usize = 24;

/// Where the mist is: how far it has lifted and how far its colors drifted.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mist {
    /// How far the front has risen, 0 covering the card to 1 clear.
    pub lift: f32,
    /// How far the colors have moved along their gradient, 0 to 1.
    pub drift: f32,
    /// How strongly it shows, 1 at full.
    pub strength: f32,
    /// The user wants less motion: nothing moves, and the mark does not fade in.
    pub still: bool,
}

/// The mist on a card marked fresh `age` ago, `None` once it is clear.
pub fn mist(age: Duration, still: bool) -> Option<Mist> {
    crate::activity::glow(age, still)?;
    if still {
        return Some(Mist { lift: 0.0, drift: 0.0, strength: STILL_STRENGTH, still });
    }
    let t = |from: Duration, over: Duration| (age.saturating_sub(from).as_secs_f32() / over.as_secs_f32()).min(1.0);
    Some(Mist { lift: motion::lift(t(LIFT_START, LIFT)), drift: t(Duration::ZERO, DRIFT), strength: 1.0, still })
}

/// Cards wear the mist. A group is a frame and a shape keeps its halo.
pub fn covers(kind: &NodeKind) -> bool {
    !matches!(kind, NodeKind::Group | NodeKind::Shape { .. })
}

/// The hues from top to bottom, with each stop's place along the gradient,
/// its lightness offset and its alpha.
const STOPS: [(f32, f32, f32, f32); 6] =
    [(0.0, 230.0, 0.0, 0.85), (0.25, 185.0, 0.0, 0.77), (0.45, 120.0, 0.0, 0.70), (0.62, 95.0, 0.04, 0.70), (0.80, 350.0, 0.0, 0.77), (1.0, 295.0, 0.0, 0.85)];

/// The mist's color a `fraction` of the way down the card, as it drifts. The
/// gradient is three cards tall and the card shows a third of it, sliding
/// down as `drift` grows. Colors blend in Oklab, as CSS gradients do.
fn color_at(fraction: f32, drift: f32, c: &Colors) -> Hsla {
    let along = ((2.0 * drift + fraction) / 3.0).clamp(0.0, 1.0);
    let upper = STOPS.iter().position(|s| s.0 >= along).unwrap_or(STOPS.len() - 1).max(1);
    let (a, b) = (STOPS[upper - 1], STOPS[upper]);
    let t = ((along - a.0) / (b.0 - a.0)).clamp(0.0, 1.0);
    let (l, chroma) = mist_tone(c);
    let lab = |s: (f32, f32, f32, f32)| (l + s.2, chroma * s.1.to_radians().cos(), chroma * s.1.to_radians().sin());
    let (la, aa, ba) = lab(a);
    let (lb, ab, bb) = lab(b);
    let mix = |x: f32, y: f32| x + (y - x) * t;
    let (a_axis, b_axis) = (mix(aa, ab), mix(ba, bb));
    style::oklch(mix(la, lb), a_axis.hypot(b_axis), b_axis.atan2(a_axis).to_degrees()).opacity(mix(a.3, b.3))
}

/// The mist's lightness and chroma: pale on light cards, deeper on dark ones.
fn mist_tone(c: &Colors) -> (f32, f32) {
    let (l, chroma) = c.claude;
    (if c.dark { l - 0.12 } else { l + 0.22 }, chroma * 0.55)
}

/// Claude's color at `hue`, in the theme's lightness and chroma.
pub fn claude(c: &Colors, hue: f32) -> Hsla {
    style::oklch(c.claude.0, c.claude.1, hue)
}

/// The color of Claude's mark: its own, with a fifth of the text's in it.
pub fn mark_color(c: &Colors) -> Hsla {
    claude(c, 295.0).blend(c.neutral_10.opacity(0.2))
}

/// How opaque the mist is at `y`, given the front's place: clear below it,
/// whole from `feather` above it.
fn veil(y: f32, front: f32, feather: f32) -> f32 {
    ((front - y) / feather).clamp(0.0, 1.0)
}

/// The y edges of the bands over a card `height` tall: a band as tall as the
/// corner radius at each end, so it can carry the rounded corners, and `BANDS`
/// between.
fn band_edges(height: f32, radius: f32) -> Vec<f32> {
    let radius = radius.min(height / 2.0);
    let inner = height - 2.0 * radius;
    let mut edges = vec![0.0, radius];
    edges.extend((1..=BANDS).map(|i| radius + inner * i as f32 / BANDS as f32));
    edges.push(height);
    edges.dedup();
    edges
}

/// The mist over a card, painted inside its bounds with its corners.
pub fn view(mist: Mist, c: &Colors) -> Canvas<()> {
    let c = *c;
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let rem = window.rem_size();
            let height = f32::from(bounds.size.height);
            if height <= 0.0 {
                return;
            }
            let radius = f32::from(len(style::RADII.card).to_pixels(rem));
            let feather = f32::from(len(FEATHER).to_pixels(rem));
            let front = (1.0 - mist.lift) * (height + feather);
            let edges = band_edges(height, radius);
            let last = edges.len() - 2;
            for (i, pair) in edges.windows(2).enumerate() {
                let (top, bottom) = (pair[0], pair[1].min(front));
                if bottom <= top {
                    break;
                }
                let tint = |y: f32| faded(color_at(y / height, mist.drift, &c), veil(y, front, feather) * mist.strength);
                let rounded = |on: bool| if on { px(radius.min(height / 2.0)) } else { px(0.) };
                let corners = Corners {
                    top_left: rounded(i == 0),
                    top_right: rounded(i == 0),
                    bottom_left: rounded(i == last && bottom == height),
                    bottom_right: rounded(i == last && bottom == height),
                };
                let at = gpui::Bounds::new(bounds.origin + gpui::point(px(0.), px(top)), gpui::size(bounds.size.width, px(bottom - top)));
                let fade = linear_gradient(180., linear_color_stop(tint(top), 0.), linear_color_stop(tint(bottom), 1.));
                window.paint_quad(fill(at, fade).corner_radii(corners));
            }
        },
    )
    .absolute()
    .size_full()
}

fn faded(color: Hsla, by: f32) -> Hsla {
    Hsla { a: color.a * by, ..color }
}

/// How long the mark takes to fade in on a card Claude just wrote.
pub const MARK_FADE: Duration = Duration::from_millis(400);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backdrop::{Backdrop, DarkTheme};
    use crate::style::{Accent, colors_for};
    use gpui_component::ThemeMode;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn the_mist_covers_at_the_start_and_holds_until_its_lift() {
        for age in [0, 500, 1100] {
            let m = mist(ms(age), false).unwrap();
            assert_eq!((m.lift, m.strength, m.still), (0.0, 1.0, false), "at {age}ms");
        }
    }

    #[test]
    fn the_front_rises_from_the_bottom_to_the_top_and_the_mist_is_gone_when_the_fresh_mark_ends() {
        let lift = |age| mist(ms(age), false).unwrap().lift;
        assert!(lift(1500) > 0.0 && lift(1500) < 0.25, "slow to leave");
        assert!(lift(2050) > 0.72 && lift(2050) < 0.74, "ahead of the clock at the middle: the curve is quick through it");
        assert!(lift(2900) > 0.97, "landing softly");
        assert_eq!(mist(ms(3000), false), None);
    }

    #[test]
    fn the_colors_drift_the_whole_time() {
        let drift = |age| mist(ms(age), false).unwrap().drift;
        assert_eq!(drift(0), 0.0);
        assert!(drift(1700) > 0.49 && drift(1700) < 0.51);
        assert!(drift(2999) > drift(1700));
    }

    #[test]
    fn with_less_motion_the_mist_stays_still_and_faint_then_goes() {
        let m = mist(ms(2900), true).unwrap();
        assert_eq!((m.lift, m.drift, m.strength, m.still), (0.0, 0.0, 0.7, true));
        assert_eq!(mist(ms(3000), true), None);
    }

    #[test]
    fn only_cards_wear_the_mist() {
        use brain_core::{Form, NodeKind};
        assert!(covers(&NodeKind::Note));
        assert!(!covers(&NodeKind::Group));
        assert!(!covers(&NodeKind::Shape { form: Form::Rect }));
    }

    #[test]
    fn the_veil_is_clear_below_the_front_and_whole_a_feather_above_it() {
        assert_eq!([veil(120.0, 100.0, 56.0), veil(100.0, 100.0, 56.0), veil(72.0, 100.0, 56.0), veil(44.0, 100.0, 56.0), veil(0.0, 100.0, 56.0)], [0.0, 0.0, 0.5, 1.0, 1.0]);
    }

    #[test]
    fn the_bands_end_on_the_corners_and_tile_the_card() {
        let edges = band_edges(200.0, 22.0);
        assert_eq!((edges[0], edges[1], edges[edges.len() - 2], edges[edges.len() - 1]), (0.0, 22.0, 178.0, 200.0));
        assert_eq!(edges.len(), BANDS + 3);
        assert_eq!(band_edges(30.0, 22.0), [0.0, 15.0, 30.0], "a card shorter than two corners is split in two");
    }

    #[test]
    fn claude_wears_each_themes_lightness_and_chroma() {
        let blue = Accent::from_preference(None);
        let of = |theme| colors_for(ThemeMode::Dark, Backdrop { dark_theme: theme, ..Backdrop::DEFAULT }, blue).claude;
        assert_eq!(colors_for(ThemeMode::Light, Backdrop::DEFAULT, blue).claude, (0.58, 0.19));
        assert_eq!(of(DarkTheme::Sepia), (0.76, 0.10));
        assert_eq!(of(DarkTheme::Blueprint), (0.50, 0.15));
        assert_eq!(of(DarkTheme::Mat), (0.50, 0.12));
    }

    #[test]
    fn the_mist_is_pale_on_light_cards_and_deeper_on_dark_ones() {
        let blue = Accent::from_preference(None);
        let light = colors_for(ThemeMode::Light, Backdrop::DEFAULT, blue);
        let dark = colors_for(ThemeMode::Dark, Backdrop::DEFAULT, blue);
        let (l, chroma) = mist_tone(&light);
        assert!((l - 0.80).abs() < 1e-5 && (chroma - 0.1045).abs() < 1e-5);
        let (l, chroma) = mist_tone(&dark);
        assert!((l - 0.64).abs() < 1e-5 && (chroma - 0.055).abs() < 1e-5);
    }

    #[test]
    fn the_mist_veils_the_text_at_full_strength() {
        let c = colors_for(ThemeMode::Light, Backdrop::DEFAULT, Accent::from_preference(None));
        assert!(color_at(0.0, 0.0, &c).a >= 0.8);
        assert!(color_at(0.5, 0.5, &c).a >= 0.7);
    }
}
