//! The Bruma: what Claude writes arrives under a mist in the theme's own
//! colors that veils it. While it covers the card its colors swing back and
//! forth and soft lights wander over it; then it lifts from the bottom up and
//! leaves the card clear.
//!
//! Picked on 2026-12-18 from an in-app prototype of palette, intensity,
//! motion and sparkles: the theme's accent (over a fixed rainbow, a cool
//! iridescent, warm coral and a single violet), vivid (over soft and
//! medium), flowing (over calm and swirl), and no sparkles (over a falling
//! glitter curtain and a hem of glitter on the lifting edge). The rainbow
//! read as olive over the card and the soft tones as washed out.
//!
//! GPUI has no backdrop blur, so the mist is opaque: its colors are laid
//! over the card's surface, and only the feathered front of the lift shows
//! what is under it. Its gradient has more stops than GPUI's two, so it is painted
//! as stacked bands, each a two-stop gradient.

use crate::style::{self, Colors, len, motion};
use brain_core::NodeKind;
use gpui::{Canvas, Corners, Hsla, Styled as _, canvas, fill, linear_color_stop, linear_gradient, px};
use std::time::Duration;

/// When the mist starts to lift, and how long the lift takes: it is clear when
/// the fresh mark ends.
const LIFT_START: Duration = Duration::from_millis(1100);
const LIFT: Duration = Duration::from_millis(1900);
/// How long the colors take to cross their gradient; then they swing back.
const DRIFT: Duration = Duration::from_millis(1900);
/// The mist's chroma, as a share of Claude's, and how much more of each
/// stop's color covers the card than its own alpha says.
const CHROMA_SHARE: f32 = 1.35;
const COVER: f32 = 1.2;
/// The soft lights wandering over the mist, and how fast they go round.
const LIGHTS: u32 = 3;
const LIGHT_SPEED: f32 = 0.35;
/// The soft edge above the front, in px at zoom 1.
const FEATHER: f32 = 56.0;
/// How long the mist takes to come in: over a card Claude changed it veils
/// the text, and a card Claude made fades in under it, already veiled.
const ENTER: Duration = motion::SMALL;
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
    /// How far a card Claude just made has faded in, 0 to 1; 1 for any other.
    pub appear: f32,
    /// Seconds since the card was marked: the lights' clock.
    pub time: f32,
    /// Sets where on this card the lights go, so each card has its own and
    /// keeps them from frame to frame.
    pub seed: u32,
}

/// The mist on a card marked fresh `age` ago, `None` once it is clear.
/// `born` says Claude made the card rather than changed it.
pub fn mist(age: Duration, still: bool, born: bool) -> Option<Mist> {
    crate::activity::glow(age, still)?;
    if still {
        return Some(Mist { lift: 0.0, drift: 0.0, strength: STILL_STRENGTH, still, appear: 1.0, time: 0.0, seed: 0 });
    }
    let t = |from: Duration, over: Duration| (age.saturating_sub(from).as_secs_f32() / over.as_secs_f32()).min(1.0);
    let enter = motion::small(t(Duration::ZERO, ENTER));
    // A new card comes in whole under a full mist, so its text never shows;
    // over a card that was there the mist itself comes in.
    let (strength, appear) = if born { (1.0, enter) } else { (enter, 1.0) };
    // Across the gradient and back, for as long as the mist lasts.
    let swing = (age.as_secs_f32() / DRIFT.as_secs_f32()) % 2.0;
    let drift = if swing > 1.0 { 2.0 - swing } else { swing };
    Some(Mist { lift: motion::lift(t(LIFT_START, LIFT)), drift, strength, still, appear, time: age.as_secs_f32(), seed: 0 })
}

/// Cards wear the mist. A group is a frame and a shape keeps its halo.
pub fn covers(kind: &NodeKind) -> bool {
    !matches!(kind, NodeKind::Group | NodeKind::Shape { .. })
}

/// The gradient's stops from top to bottom: each one's place along it, how
/// far its hue turns from the theme's accent, and its alpha.
const STOPS: [(f32, f32, f32); 6] = [(0.0, -40.0, 0.85), (0.25, -20.0, 0.77), (0.45, 0.0, 0.70), (0.62, 20.0, 0.70), (0.80, 40.0, 0.77), (1.0, 0.0, 0.85)];

/// The mist's color a `fraction` of the way down the card, as it drifts. The
/// gradient is three cards tall and the card shows a third of it, sliding
/// down as `drift` grows. Colors blend in Oklab, as CSS gradients do.
fn color_at(fraction: f32, drift: f32, c: &Colors) -> Hsla {
    let along = ((2.0 * drift + fraction) / 3.0).clamp(0.0, 1.0);
    let upper = STOPS.iter().position(|s| s.0 >= along).unwrap_or(STOPS.len() - 1).max(1);
    let (a, b) = (STOPS[upper - 1], STOPS[upper]);
    let t = ((along - a.0) / (b.0 - a.0)).clamp(0.0, 1.0);
    let (l, chroma) = mist_tone(c);
    let accent = style::oklch_hue(c.color_1);
    let lab = |s: (f32, f32, f32)| {
        let hue = (accent + s.1).to_radians();
        (l, chroma * hue.cos(), chroma * hue.sin())
    };
    let (la, aa, ba) = lab(a);
    let (lb, ab, bb) = lab(b);
    let mix = |x: f32, y: f32| x + (y - x) * t;
    let (a_axis, b_axis) = (mix(aa, ab), mix(ba, bb));
    style::oklch(mix(la, lb), a_axis.hypot(b_axis), b_axis.atan2(a_axis).to_degrees()).opacity((mix(a.2, b.2) * COVER).min(1.0))
}

/// The mist's lightness and chroma: pale on light cards, deeper on dark ones.
fn mist_tone(c: &Colors) -> (f32, f32) {
    let (l, chroma) = c.claude;
    (if c.dark { l - 0.12 } else { l + 0.22 }, chroma * CHROMA_SHARE)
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
                // Laid over the card's surface, so it is opaque wherever it is whole.
                let tint = |y: f32| faded(c.popup.blend(color_at(y / height, mist.drift, &c)), veil(y, front, feather) * mist.strength);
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
            let (width, origin) = (f32::from(bounds.size.width), bounds.origin);
            for light in lights(mist, width, height, front, feather) {
                // The far end of the gradient from the band under it, with a sheen
                // of white, so it reads as light moving over the mist.
                let tint = Hsla { a: 1.0, ..color_at(light.far, mist.drift, &c) }.blend(gpui::white().opacity(light.sheen));
                let at = gpui::Bounds::new(origin + gpui::point(px(light.x - light.r / 2.0), px(light.y - light.r / 2.0)), gpui::size(px(light.r), px(light.r)));
                window.paint_drop_shadows(
                    at,
                    Corners::all(px(light.r / 2.0)),
                    &[gpui::BoxShadow {
                        color: Hsla { a: light.alpha, ..tint },
                        offset: gpui::point(px(0.), px(0.)),
                        blur_radius: px(light.r * 0.5),
                        spread_radius: px(light.r * 0.15),
                        inset: false,
                    }],
                );
            }
        },
    )
    .absolute()
    .size_full()
}

fn faded(color: Hsla, by: f32) -> Hsla {
    Hsla { a: color.a * by, ..color }
}

/// A fixed pseudo-random number in 0..1 for `i`, `salt` and a card's `seed`.
fn rand(seed: u32, i: u32, salt: u32) -> f32 {
    let mut x = i.wrapping_mul(0x9e37_79b9) ^ salt.wrapping_mul(0x85eb_ca6b) ^ seed.wrapping_mul(0xc2b2_ae35);
    x ^= x >> 15;
    x = x.wrapping_mul(0x2c1b_3c6d);
    x ^= x >> 12;
    (x % 10_000) as f32 / 10_000.0
}

/// A soft light over the mist: its center and size in px from the card's
/// top left, where along the gradient its color comes from, how much white
/// is in it and how strong it shows.
#[derive(Debug, PartialEq)]
struct Light {
    x: f32,
    y: f32,
    r: f32,
    far: f32,
    sheen: f32,
    alpha: f32,
}

/// The lights wandering over a card `w` by `h`, on slow looping paths kept
/// inside the card, so nothing shows past its rounded corners, and gone as
/// the lifting front reaches them. None when the user wants less motion.
fn lights(mist: Mist, w: f32, h: f32, front: f32, feather: f32) -> Vec<Light> {
    if mist.still || mist.strength <= 0.0 {
        return Vec::new();
    }
    let t = mist.time * LIGHT_SPEED;
    let rand = |i: u32, salt: u32| rand(mist.seed, i, salt);
    (0..LIGHTS)
        .filter_map(|i| {
            let phase = rand(i, 11) * std::f32::consts::TAU;
            let (fx, fy) = (0.5 + rand(i, 12) * 0.6, 0.4 + rand(i, 13) * 0.5);
            let r = w.min(h) * (0.26 + rand(i, 14) * 0.16);
            // Its soft edge reaches about this far past its center.
            let reach = r * 1.15;
            let (room_x, room_y) = ((w / 2.0 - reach).max(0.0), (h / 2.0 - reach).max(0.0));
            let x = w / 2.0 + room_x * (t * fx + phase).sin();
            let y = h / 2.0 + room_y * (t * fy + phase * 1.7).cos();
            let under = ((front - feather - y - reach) / feather + 1.0).clamp(0.0, 1.0);
            let far = if y / h < 0.5 { 0.85 + rand(i, 15) * 0.15 } else { rand(i, 15) * 0.15 };
            (under > 0.0).then(|| Light { x, y, r, far, sheen: 0.22 + rand(i, 16) * 0.12, alpha: 0.8 * mist.strength * under })
        })
        .collect()
}

/// How long the mark takes to fade in on a card Claude just wrote.
pub const MARK_FADE: Duration = Duration::from_millis(400);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backdrop::{Backdrop, Theme};
    use crate::style::{Accent, colors_for};

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn the_mist_covers_at_the_start_and_holds_until_its_lift() {
        for age in [0, 500, 1100] {
            let m = mist(ms(age.max(200)), false, false).unwrap();
            assert_eq!((m.lift, m.strength, m.still), (0.0, 1.0, false), "at {age}ms");
        }
    }

    #[test]
    fn the_front_rises_from_the_bottom_to_the_top_and_the_mist_is_gone_when_the_fresh_mark_ends() {
        let lift = |age| mist(ms(age), false, false).unwrap().lift;
        assert!(lift(1500) > 0.0 && lift(1500) < 0.25, "slow to leave");
        assert!(lift(2050) > 0.72 && lift(2050) < 0.74, "ahead of the clock at the middle: the curve is quick through it");
        assert!(lift(2900) > 0.97, "landing softly");
        assert_eq!(mist(ms(3000), false, false), None);
    }

    #[test]
    fn the_colors_swing_across_the_gradient_and_back_the_whole_time() {
        let drift = |age| mist(ms(age), false, false).unwrap().drift;
        assert_eq!(drift(0), 0.0);
        assert!((drift(950) - 0.5).abs() < 0.01, "half way across");
        assert!(drift(1890) > 0.99, "across by DRIFT");
        assert!((drift(2850) - 0.5).abs() < 0.01, "half way back");
        assert!(drift(2999) < drift(2850), "still moving at the end");
    }

    #[test]
    fn with_less_motion_the_mist_stays_still_and_faint_then_goes() {
        let m = mist(ms(2900), true, false).unwrap();
        assert_eq!((m.lift, m.drift, m.strength, m.still, m.appear), (0.0, 0.0, 0.7, true, 1.0));
        assert_eq!(mist(ms(3000), true, false), None);
    }

    #[test]
    fn the_mist_comes_in_over_a_changed_card_and_a_new_card_comes_in_under_it() {
        let changed = |age| mist(ms(age), false, false).unwrap();
        assert_eq!((changed(0).strength, changed(0).appear), (0.0, 1.0), "the text shows until the mist comes");
        assert!(changed(100).strength > 0.5 && changed(100).strength < 1.0, "quick out of the gate");
        assert_eq!(changed(200).strength, 1.0);
        let born = |age| mist(ms(age), false, true).unwrap();
        assert_eq!((born(0).strength, born(0).appear), (1.0, 0.0), "a new card is veiled from its first frame");
        assert_eq!(born(200).appear, 1.0);
    }

    #[test]
    fn the_whole_mist_is_opaque_so_no_text_shows_through() {
        for theme in [Theme::Default, Theme::Sepia, Theme::Blueprint, Theme::Mat] {
            let c = colors_for(Backdrop { theme, ..Backdrop::DEFAULT }, Accent::from_preference(None));
            for i in 0..=10 {
                let tint = c.popup.blend(color_at(i as f32 / 10.0, 0.3, &c));
                assert!((tint.a - 1.0).abs() < 1e-4, "{theme:?} at {i}: {tint:?}");
            }
        }
    }

    #[test]
    fn the_mist_takes_its_hues_from_the_theme_s_accent() {
        for theme in [Theme::Default, Theme::Sepia, Theme::Blueprint, Theme::Mat] {
            let c = colors_for(Backdrop { theme, ..Backdrop::DEFAULT }, Accent::from_preference(None));
            let accent = style::oklch_hue(c.color_1);
            // The stop at 0.45 along the gradient is the accent itself: the
            // card's top shows it once the colors have drifted 0.675.
            let middle = style::oklch_hue(color_at(0.0, 0.675, &c));
            let off = ((middle - accent + 540.0) % 360.0 - 180.0).abs();
            // Vivid chroma takes a bright blue past sRGB, and clamping it back turns
            // the hue a little: near the accent, not on it.
            assert!(off < 25.0, "{theme:?}: accent {accent}, mist {middle}");
        }
    }

    #[test]
    fn lights_wander_inside_the_card_and_go_with_the_lift() {
        let at = |age| Mist { seed: 7, ..mist(ms(age), false, false).unwrap() };
        let (w, h, feather) = (280.0, 180.0, 56.0);
        let covering = lights(at(600), w, h, h + feather, feather);
        assert_eq!(covering.len(), LIGHTS as usize);
        for l in &covering {
            assert!(l.x - l.r * 1.15 >= -0.01 && l.x + l.r * 1.15 <= w + 0.01, "{l:?}");
            assert!(l.y - l.r * 1.15 >= -0.01 && l.y + l.r * 1.15 <= h + 0.01, "{l:?}");
        }
        assert_ne!(lights(at(600), w, h, h + feather, feather), lights(at(900), w, h, h + feather, feather), "they move");
        assert!(lights(at(600), w, h, 0.0, feather).is_empty(), "gone once the front has passed");
        let other = Mist { seed: 8, ..at(600) };
        assert_ne!(lights(other, w, h, h + feather, feather), covering, "each card its own");
    }

    #[test]
    fn with_less_motion_there_are_no_lights() {
        let still = mist(ms(500), true, false).unwrap();
        assert!(lights(still, 280.0, 180.0, 236.0, 56.0).is_empty());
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
        let of = |theme| colors_for(Backdrop { theme, ..Backdrop::DEFAULT }, blue).claude;
        assert_eq!(of(Theme::Default), (0.58, 0.19));
        assert_eq!(of(Theme::Sepia), (0.76, 0.10));
        assert_eq!(of(Theme::Blueprint), (0.50, 0.15));
        assert_eq!(of(Theme::Mat), (0.50, 0.12));
    }

    #[test]
    fn the_mist_is_pale_on_light_cards_and_deeper_on_dark_ones() {
        let blue = Accent::from_preference(None);
        let light = colors_for(Backdrop::DEFAULT, blue);
        let dark = colors_for(Backdrop { theme: Theme::Sepia, ..Backdrop::DEFAULT }, blue);
        let (l, chroma) = mist_tone(&light);
        assert!((l - 0.80).abs() < 1e-5 && (chroma - 0.2565).abs() < 1e-5, "vivid: past Claude's own chroma");
        let (l, chroma) = mist_tone(&dark);
        assert!((l - 0.64).abs() < 1e-5 && (chroma - 0.135).abs() < 1e-5);
    }

    #[test]
    fn the_mist_veils_the_text_at_full_strength() {
        let c = colors_for(Backdrop::DEFAULT, Accent::from_preference(None));
        assert!(color_at(0.0, 0.0, &c).a >= 0.8);
        assert!(color_at(0.5, 0.5, &c).a >= 0.7);
    }
}
