//! The window's title bar, drawn by the app in place of the native one: the
//! traffic lights, a separator and the board switcher on the left and,
//! centered, a field-like trigger for the jump palette. The trays (`trays`)
//! end it on the right. Everything in it
//! shares the traffic lights' center line. On Windows the app menu's button
//! and the switcher start the bar and gpui-component's window buttons end it.
//! It overlays the canvas so canvas coordinates stay window coordinates.

use crate::app_menu;
use crate::canvas::Canvas;
use crate::style::{self, Colors, ICON_MAGNIFYING_GLASS, Typography as _, len, space, text, weight};
use crate::toolbar::{CONTROL_HEIGHT, icon};
use crate::trays;
use gpui::{
    Div, InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, Pixels, Point,
    Styled as _, div, point, prelude::FluentBuilder as _, px, transparent_black,
};
use gpui_component::TitleBar;

/// XS of room above and below a control: as tall as a unified macOS title bar.
pub const HEIGHT: f32 = space::XS * 2. + CONTROL_HEIGHT;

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

/// Where the board switcher starts: XXS after the separator on macOS.
/// Elsewhere the window has no traffic lights and no separator, and the app
/// menu's button starts the bar, so XXS after that button.
pub const SWITCHER_LEFT: f32 = if cfg!(target_os = "macos") {
    SEPARATOR_LEFT + 1. + space::XXS
} else {
    app_menu::BUTTON_LEFT + app_menu::BUTTON_WIDTH + space::XXS
};

/// What gpui-component draws at the bar's right end off macOS: minimize,
/// maximize and close, each as wide as its own title bar is tall.
fn window_buttons_width() -> f32 {
    3. * f32::from(gpui_component::TITLE_BAR_HEIGHT)
}

pub fn render(canvas: &Canvas, window_width: Pixels, cx: &mut gpui::Context<Canvas>) -> impl IntoElement {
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

    // The bar's own listeners run first (window moves, double-click zoom);
    // the canvas below must not also treat the press as a click on it.
    #[cfg(not(target_os = "windows"))]
    let bar = div().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
    // Windows moves and zooms the window itself, but only for a press nothing
    // handled, so the canvas is told to let this one go by instead.
    #[cfg(target_os = "windows")]
    let bar = div().on_mouse_down(MouseButton::Left, cx.listener(|canvas, _, _, _| canvas.press_on_title_bar = true));

    // No edge or fill of its own: cards pass under it, and its controls have fills.
    let title_bar = TitleBar::new().h(len(HEIGHT)).border_b_0().bg(transparent_black());
    let title_bar = if cfg!(target_os = "macos") {
        // The padding replaces the room gpui-component keeps for the traffic lights.
        title_bar.pl(px(SEPARATOR_LEFT)).pr(px(space::S))
    } else {
        // The window buttons sit flush with the right edge.
        title_bar.pl(px(app_menu::BUTTON_LEFT)).pr_0()
    };
    let left = side()
        .gap(len(space::XXS))
        .when(cfg!(target_os = "macos"), |el| {
            el.child(div().flex_none().h(len(text::S.size)).border_l_1().border_color(c.page_text.opacity(0.1)))
        })
        // As wide as the window buttons, counted from the window's edge, keeps
        // the field centered in the window.
        .when(!cfg!(target_os = "macos"), |el| el.flex_basis(px(window_buttons_width() - app_menu::BUTTON_LEFT)))
        .when(app_menu::SHOWN, |el| el.child(app_menu::button(canvas, cx)))
        .child(crate::boards::switcher(canvas, cx));

    // The trays end the bar, or sit beside the window buttons. On macOS their
    // side takes up the difference between the bar's paddings.
    let right = side()
        .justify_end()
        .when(cfg!(target_os = "macos"), |el| el.min_w(px(trays::WIDTH)).flex_basis(px(SEPARATOR_LEFT - space::S)))
        .when(!cfg!(target_os = "macos"), |el| el.min_w(px(trays::WIDTH + space::XS)).pr(px(space::XS)))
        .child(trays::buttons(canvas, cx));

    // The title bar's own box for its children grows with them, so the row is
    // held to the room it has: that is what narrows the search field.
    let room = window_width
        - if cfg!(target_os = "macos") {
            px(SEPARATOR_LEFT + space::S)
        } else if cfg!(target_os = "windows") {
            px(app_menu::BUTTON_LEFT + window_buttons_width())
        } else {
            px(app_menu::BUTTON_LEFT)
        };

    bar.absolute().top_0().left_0().right_0().child(
        title_bar.child(div().flex_1().min_w_0().max_w(room).flex().items_center().gap(len(space::XS)).child(left).child(trigger).child(right)),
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
        .bg(c.neutral_1)
        .shadow(vec![style::ring_hairline(c)])
        .text_style(text::S)
        .font_weight(weight::REGULAR)
        .child(icon(ICON_MAGNIFYING_GLASS, c.neutral_7))
}
