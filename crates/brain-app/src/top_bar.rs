//! The window's title bar, drawn by the app in place of the native one: the
//! traffic lights, a separator and the board switcher on the left and,
//! centered, a field-like trigger for the jump palette. Everything in it
//! shares the traffic lights' center line. It overlays the canvas so canvas
//! coordinates stay window coordinates.

use crate::canvas::Canvas;
use crate::style::{self, Colors, ICON_MAGNIFYING_GLASS, Typography as _, len, space, text, weight};
use crate::toolbar::{CONTROL_HEIGHT, icon};
use gpui::{
    Div, InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, Pixels, Point,
    Styled as _, div, point, px, transparent_black,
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

/// The search field's width when the window has room for it, at rest and
/// open, and its results' below it.
pub const SEARCH_WIDTH: f32 = 400.;

/// Narrower than this the field stops shrinking. The window's minimum width
/// (`main.rs`) keeps it from getting there.
const SEARCH_MIN_WIDTH: f32 = 200.;

/// The separator after the traffic lights, XS from them: a 1px line as tall
/// as Body S type, on the bar's center line.
pub const SEPARATOR_LEFT: f32 = LIGHTS_END + space::XS;

pub fn render(canvas: &Canvas, cx: &mut gpui::Context<Canvas>) -> impl IntoElement {
    let c = style::colors(cx);
    // An I-beam, and the press itself focuses the palette's input, which
    // opens in this same field: no pressed-button shift.
    let trigger = search_field(&c)
        .id("jump")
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
        .child(div().flex_1().min_w_0().truncate().child("Search every board…"));

    // Equal flexible sides center the field in the window. A long board name
    // keeps its side at its own width, which pushes the field right and then
    // narrows it, so the two never overlap.
    let side = || div().flex_1().flex().items_center();
    let bounds = canvas.search_bounds.clone();
    let trigger = trigger
        .relative()
        .min_w(px(SEARCH_MIN_WIDTH))
        // Where the field ends up, so the palette opens on exactly this spot.
        .child(
            gpui::canvas(move |b, _, _| bounds.set(b), |_, _, _, _| {})
                .absolute()
                .inset_0(),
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
            // No edge or fill of its own: `edge_fade` draws the background.
            // The padding replaces the room gpui-component keeps for the
            // traffic lights, mirrored on the right.
            TitleBar::new()
                .h(len(HEIGHT))
                .pl(px(SEPARATOR_LEFT))
                .pr(px(SEPARATOR_LEFT))
                .border_b_0()
                .bg(transparent_black())
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .items_center()
                        .gap(len(space::XS))
                        .child(
                            side()
                                .gap(len(space::XXS))
                                .child(div().flex_none().h(len(text::S.size)).border_l_1().border_color(c.neutral_4))
                                .child(crate::boards::switcher(canvas, cx)),
                        )
                        .child(trigger)
                        .child(side()),
                ),
        )
}

/// The search field, at rest in the bar and open in the palette: one shell,
/// so opening it changes what is inside, never its size or place.
pub fn search_field(c: &Colors) -> Div {
    div()
        .flex()
        .items_center()
        .gap(len(space::XS))
        .px(len(space::XS))
        .h(len(CONTROL_HEIGHT))
        .w(px(SEARCH_WIDTH))
        .rounded(len(style::RADII.s))
        .bg(c.neutral_3)
        .text_style(text::S)
        .font_weight(weight::REGULAR)
        .child(icon(ICON_MAGNIFYING_GLASS, c.neutral_7))
}
