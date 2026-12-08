//! The window's title bar, drawn by the app in place of the native one: the
//! traffic lights on the left and, centered, a field-like trigger for the
//! jump palette. It overlays the canvas so canvas coordinates stay window
//! coordinates.

use crate::canvas::Canvas;
use crate::style::{self, ICON_MAGNIFYING_GLASS, len, radius, space, weight};
use crate::toolbar::{CONTROL_HEIGHT, icon, keycap, pressable};
use gpui::{
    InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, Pixels, Point,
    Styled as _, div, linear_color_stop, linear_gradient, point, px, transparent_black,
};
use gpui_component::TitleBar;

/// XS of room above and below the jump trigger.
pub const HEIGHT: f32 = space::XS * 2. + CONTROL_HEIGHT;

/// Where macOS draws the traffic lights: vertically centered in the bar.
pub fn traffic_lights() -> Point<Pixels> {
    point(px(18.), px((HEIGHT - 14.) / 2.))
}

/// Room the traffic lights take on the left, mirrored on the right so the
/// trigger sits in the middle of the window.
const LIGHTS_WIDTH: f32 = 80.;

/// The canvas color behind the bar, fading from neutral-1 to none and
/// reaching L below the bar so cards pass softly under it. A separate layer
/// with no listeners: the canvas still takes presses where it shows through.
pub fn fade(cx: &gpui::Context<Canvas>) -> impl IntoElement {
    let c = style::colors(cx);
    div()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .h(len(HEIGHT + space::L))
        .bg(linear_gradient(
            180.,
            linear_color_stop(c.neutral_1, 0.35),
            linear_color_stop(c.neutral_1.opacity(0.), 1.),
        ))
}

pub fn render(canvas: &Canvas, cx: &mut gpui::Context<Canvas>) -> impl IntoElement {
    let c = style::colors(cx);
    // Looks like the Autocomplete input it opens: neutral-3 fill, muted placeholder.
    let trigger = pressable("jump", &c, cx, |canvas, window, cx| canvas.open_palette(window, cx))
        .w(px(360.))
        .bg(c.neutral_3)
        .font_weight(weight::REGULAR)
        .text_color(c.neutral_7)
        .child(icon(ICON_MAGNIFYING_GLASS, c.neutral_7))
        .child(div().flex_1().truncate().child("Search every board…"))
        .child(
            div()
                .flex()
                .gap(len(space::XXS))
                .child(keycap("⌘", c.neutral_4, &c))
                .child(keycap("K", c.neutral_4, &c)),
        );

    div()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        // The bar's own listeners run first (window moves, double-click zoom);
        // the canvas below must not also treat the press as a click on it.
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            // No edge or fill of its own: `fade` draws the background.
            TitleBar::new()
                .h(len(HEIGHT))
                .border_b_0()
                .bg(transparent_black())
                .child(
                div()
                    .flex_1()
                    .flex()
                    .justify_center()
                    .pr(px(LIGHTS_WIDTH))
                    .child(trigger.rounded(len(radius::S))),
            ),
        )
        .child(crate::boards::switcher(canvas, cx))
}
