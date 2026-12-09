//! The window's title bar, drawn by the app in place of the native one: the
//! traffic lights, a separator and the board switcher on the left and,
//! centered, a field-like trigger for the jump palette. Everything in it
//! shares the traffic lights' center line. It overlays the canvas so canvas
//! coordinates stay window coordinates.

use crate::canvas::Canvas;
use crate::style::{self, ICON_MAGNIFYING_GLASS, Typography as _, len, space, text, weight};
use crate::toolbar::{CONTROL_HEIGHT, icon, keycap};
use gpui::{
    InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, Pixels, Point,
    Styled as _, div, linear_color_stop, linear_gradient, point, px, transparent_black,
};
use gpui_component::TitleBar;

/// XXS of room above and below a control.
pub const HEIGHT: f32 = space::XXS * 2. + CONTROL_HEIGHT;

/// The traffic lights' size and where macOS draws the first one.
const LIGHT: f32 = 14.;
const LIGHTS_LEFT: f32 = 18.;
/// Where the third light ends: three lights and the two 9px gaps between them.
pub const LIGHTS_END: f32 = LIGHTS_LEFT + LIGHT * 3. + 9. * 2.;

/// Where macOS draws the traffic lights: vertically centered in the bar.
pub fn traffic_lights() -> Point<Pixels> {
    point(px(LIGHTS_LEFT), px((HEIGHT - LIGHT) / 2.))
}

/// Room gpui-component's title bar keeps for the traffic lights, mirrored
/// on the right so the trigger sits in the middle of the window.
const LIGHTS_WIDTH: f32 = 80.;

/// The search field's width at rest; open, it widens to the palette's.
pub const TRIGGER_WIDTH: f32 = 320.;

/// The separator after the traffic lights, XS from them: a 1px line as tall
/// as Body S type, on the bar's center line.
pub const SEPARATOR_LEFT: f32 = LIGHTS_END + space::XS;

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
            linear_color_stop(c.canvas, 0.35),
            linear_color_stop(c.canvas.opacity(0.), 1.),
        ))
}

pub fn render(canvas: &Canvas, cx: &mut gpui::Context<Canvas>) -> impl IntoElement {
    let c = style::colors(cx);
    // The resting state of the palette's input, which opens right on top of
    // it: same fill, icon, placeholder and line. It behaves like a field too:
    // an I-beam, and the press itself focuses it, with no pressed-button shift.
    let trigger = div()
        .id("jump")
        .flex()
        .items_center()
        .gap(len(space::XS))
        .px(len(space::XS))
        .py(len(space::XXS))
        .w(px(TRIGGER_WIDTH))
        .rounded(len(c.radius.s))
        .bg(c.neutral_3)
        .text_style(text::S)
        .font_weight(weight::REGULAR)
        .text_color(c.neutral_7)
        .cursor_text()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|canvas, _, window, cx| {
                // Also keeps the title bar from turning the press into a window move.
                window.prevent_default();
                cx.stop_propagation();
                canvas.open_palette(window, cx);
            }),
        )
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
                    .child(trigger),
            ),
        )
        .child(
            div()
                .absolute()
                .left(px(SEPARATOR_LEFT))
                .top(len((HEIGHT - text::S.size) / 2.))
                .h(len(text::S.size))
                .border_l_1()
                .border_color(c.neutral_4),
        )
        .child(crate::boards::switcher(canvas, cx))
}
