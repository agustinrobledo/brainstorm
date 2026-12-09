//! The canvas color fading in at the window's four edges, so cards pass
//! softly under the bars and out at the sides.
//!
//! A two-stop gradient falls off in a straight line and shows a crease where
//! it starts and ends. These follow an eased curve instead (smootherstep:
//! flat at both ends), drawn as a stack of short two-stop strips because GPUI
//! gradients take only two stops. Strips meet on whole pixels so no seam shows.
//! No listeners: the canvas still takes presses where a fade covers it.

use crate::style::{self, len};
use gpui::{Div, Hsla, IntoElement, ParentElement as _, Styled as _, div, linear_color_stop, linear_gradient};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Edge {
    Top,
    Bottom,
    Left,
    Right,
}

/// Strips per fade: enough that the curve reads as one smooth falloff.
const STEPS: usize = 12;

/// How opaque a fade is at `t`, 0 at the edge and 1 where it ends: solid
/// through `hold`, then easing out to nothing with no crease at either end.
pub fn alpha(t: f32, hold: f32) -> f32 {
    if t <= hold {
        return 1.0;
    }
    let x = ((t - hold) / (1.0 - hold)).clamp(0.0, 1.0);
    1.0 - x * x * x * (x * (x * 6.0 - 15.0) + 10.0)
}

/// Where each strip starts and ends, in whole pixels from the edge, with the
/// fade's opacity at both: a solid strip through `hold`, then `STEPS` more.
fn strips(extent: f32, hold: f32) -> Vec<(f32, f32, f32, f32)> {
    let extent = extent.round();
    let mut bounds = vec![0.0];
    bounds.extend((0..=STEPS).map(|i| (extent * (hold + (1.0 - hold) * i as f32 / STEPS as f32)).round()));
    bounds
        .windows(2)
        .filter(|w| w[1] > w[0])
        .map(|w| (w[0], w[1], alpha(w[0] / extent, hold), alpha(w[1] / extent, hold)))
        .collect()
}

/// A fade `extent` deep along `edge`, solid for the first `hold` of it.
pub fn fade(edge: Edge, extent: f32, hold: f32, color: Hsla) -> impl IntoElement {
    let along = |el: Div, edge: Edge, start: f32, depth: f32| match edge {
        Edge::Top => el.top(len(start)).left_0().right_0().h(len(depth)),
        Edge::Bottom => el.bottom(len(start)).left_0().right_0().h(len(depth)),
        Edge::Left => el.left(len(start)).top_0().bottom_0().w(len(depth)),
        Edge::Right => el.right(len(start)).top_0().bottom_0().w(len(depth)),
    };
    // Pointing inward, so each strip's first stop sits on the edge side.
    let angle = match edge {
        Edge::Top => 180.,
        Edge::Bottom => 0.,
        Edge::Left => 90.,
        Edge::Right => 270.,
    };
    along(div().absolute(), edge, 0.0, extent.round()).children(strips(extent, hold).into_iter().map(
        move |(start, end, from, to)| {
            along(div().absolute(), edge, start, end - start).bg(linear_gradient(
                angle,
                linear_color_stop(color.opacity(from), 0.),
                linear_color_stop(color.opacity(to), 1.),
            ))
        },
    ))
}

/// All four: deep under the bars, shallow at the sides.
pub fn edges(cx: &gpui::App) -> impl IntoElement {
    let c = style::colors(cx);
    div()
        .absolute()
        .inset_0()
        .child(fade(Edge::Left, SIDE, 0.0, c.canvas))
        .child(fade(Edge::Right, SIDE, 0.0, c.canvas))
        .child(fade(Edge::Top, TOP, TOP_HOLD, c.canvas))
        .child(fade(Edge::Bottom, BOTTOM, BOTTOM_HOLD, c.canvas))
}

/// Reaches L below the top bar; solid behind the bar's controls.
const TOP: f32 = crate::top_bar::HEIGHT + style::space::L;
const TOP_HOLD: f32 = 0.35;
/// As deep as the bottom bar; solid behind the lower half of its groups.
const BOTTOM: f32 = crate::bottom_bar::HEIGHT;
const BOTTOM_HOLD: f32 = 0.4;
/// The sides have no bar to sit behind: no solid part, just the falloff.
const SIDE: f32 = style::space::L;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solid_through_the_hold_then_eases_to_nothing() {
        assert_eq!(alpha(0.0, 0.3), 1.0);
        assert_eq!(alpha(0.3, 0.3), 1.0);
        assert!((alpha(0.65, 0.3) - 0.5).abs() < 1e-5);
        assert_eq!(alpha(1.0, 0.3), 0.0);
    }

    #[test]
    fn strips_tile_the_fade_on_whole_pixels_and_never_brighten() {
        let s = strips(73.4, 0.35);
        assert_eq!(s.first().unwrap().0, 0.0);
        assert_eq!(s.last().unwrap().1, 73.0);
        for w in s.windows(2) {
            assert_eq!(w[0].1, w[1].0);
            assert_eq!(w[0].3, w[1].2);
        }
        for (start, end, from, to) in s {
            assert_eq!(start.fract(), 0.0);
            assert_eq!(end.fract(), 0.0);
            assert!(to <= from);
        }
    }
}
