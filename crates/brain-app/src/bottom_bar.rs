//! The bottom bar: three toolbar groups floating over the canvas. On the left,
//! Shortcuts opens a popover listing every shortcut; in the center, Ask Claude
//! opens the lens menu; on the right, the zoom controls. Presses on the bar never reach the canvas.

use crate::canvas::Canvas;
use crate::style::{
    self, Appearance, Colors, ICON_CIRCLE_HALF, ICON_CORNERS_OUT, ICON_KEYBOARD, ICON_MINUS,
    ICON_MOON, ICON_PLUS, ICON_SPARKLE, ICON_SUN, Typography as _, len, radius, space, text, weight,
};
use crate::top_bar;
use crate::toolbar::{self, control, group, icon, keycap, vertical_separator};
use gpui::{
    Context, Div, InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, Pixels,
    Styled as _, div, linear_color_stop, linear_gradient, prelude::FluentBuilder as _, px,
};
use gpui_component::scroll::ScrollableElement as _;

/// The bar's groups and the S of room around them.
pub const HEIGHT: f32 = space::S * 2. + toolbar::GROUP_HEIGHT;

/// Each press of + or − changes the zoom by this factor.
const ZOOM_STEP: f32 = 1.25;

type Shortcut = (&'static str, &'static [&'static str]);

const GROUPS: &[(&str, &[Shortcut])] = &[
    ("Create", &[("New note", &["Double-click"]), ("Paste a link or image", &["⌘", "V"]), ("Add files", &["Drop"])]),
    (
        "Edit",
        &[
            ("Edit selected", &["Enter"]),
            ("Title to body", &["Tab"]),
            ("Change a block's kind", &["/"]),
            ("Move a block", &["⌘", "Shift", "↑↓"]),
            ("Stop editing", &["Esc"]),
            ("Delete selection", &["⌫"]),
            ("Undo", &["⌘", "Z"]),
            ("Redo", &["⌘", "Shift", "Z"]),
        ],
    ),
    (
        "Select and connect",
        &[
            ("Add to selection", &["Shift", "Click"]),
            ("Select an area", &["Drag empty space"]),
            ("Select all", &["⌘", "A"]),
            ("Connect two nodes", &["⌘", "L"]),
            ("Link from a note", &["[[Title]]"]),
            ("Label a connection", &["Double-click line"]),
            ("Group the selection", &["⌘", "G"]),
            ("Think about the selection", &["⌘", "J"]),
        ],
    ),
    (
        "Navigate",
        &[
            ("Search every board", &["⌘", "K"]),
            ("Switch board", &["⌘", "1–9"]),
            ("Pan", &["Space", "Drag"]),
            ("Zoom", &["⌘", "Scroll"]),
            ("Fit everything", &["⌘", "0"]),
        ],
    ),
];

/// A line about the request to Claude, shown beside the Shortcuts button.
pub struct Status {
    pub text: String,
    pub failed: bool,
}

/// `viewport_height` bounds the shortcuts popover to the room between the bars.
/// `asking` pairs the Ask Claude button with its open lens menu; `running` dims it.
pub fn render(
    open: bool,
    asking: bool,
    running: bool,
    zoom: f32,
    viewport_height: Pixels,
    status: Option<Status>,
    cx: &mut Context<Canvas>,
) -> impl IntoElement {
    let c = style::colors(cx);
    let shortcuts = control("shortcuts", &c, cx, |canvas, _, cx| canvas.toggle_shortcuts(cx))
        .when(open, |el| el.bg(c.neutral_3))
        .child(icon(ICON_KEYBOARD, c.neutral_10))
        .child("Shortcuts");

    let ask = control("ask-claude", &c, cx, |canvas, window, cx| canvas.toggle_lens_menu(true, window, cx))
        .when(asking, |el| el.bg(c.neutral_3))
        .when(running, |el| el.opacity(style::DIM_OPACITY).cursor_default())
        .child(icon(ICON_SPARKLE, c.neutral_10))
        .child("Ask Claude")
        .child(
            div()
                .flex()
                .gap(len(space::XXS))
                .child(keycap("⌘", c.neutral_4, &c))
                .child(keycap("J", c.neutral_4, &c)),
        );

    let zoom_out = control("zoom-out", &c, cx, |canvas, window, cx| {
        canvas.zoom_by(1.0 / ZOOM_STEP, window, cx)
    })
    .child(icon(ICON_MINUS, c.neutral_10));
    // Fixed width so the group does not shift as the digits change.
    let level = control("zoom-reset", &c, cx, |canvas, window, cx| canvas.reset_zoom(window, cx))
        .w(len(64.))
        .justify_center()
        .child(format!("{:.0}%", zoom * 100.0));
    let zoom_in =
        control("zoom-in", &c, cx, |canvas, window, cx| canvas.zoom_by(ZOOM_STEP, window, cx))
            .child(icon(ICON_PLUS, c.neutral_10));
    let fit = control("fit", &c, cx, |canvas, window, cx| canvas.fit(window, cx))
        .child(icon(ICON_CORNERS_OUT, c.neutral_10));

    // Spans the bottom edge so the canvas color can fade in behind the groups,
    // mirroring the top bar: none at the top, neutral-1 over the lower half.
    // It has no listeners, so presses between the groups still reach the canvas.
    div()
        .absolute()
        .bottom_0()
        .left_0()
        .right_0()
        .p(len(space::S))
        .bg(linear_gradient(
            0.,
            linear_color_stop(c.neutral_1, 0.5),
            linear_color_stop(c.neutral_1.opacity(0.), 1.),
        ))
        .flex()
        .items_end()
        .justify_between()
        .child(div().flex_1().min_w_0().flex().justify_start().child(group(&c).relative().child(shortcuts).children(status.map(|s| {
            div()
                .flex()
                .items_center()
                .max_w(px(360.))
                .px(len(space::XS))
                .truncate()
                .text_style(text::S)
                .text_color(if s.failed { c.error } else { c.neutral_7 })
                .child(s.text)
        })).when(open, |el| {
            // Room between the top bar and the popover's anchor, less an S margin.
            let reserved = top_bar::HEIGHT + toolbar::GROUP_HEIGHT + space::S * 3.;
            el.child(popover(&c, viewport_height - px(reserved), cx))
        })))
        // The side wrappers share the leftover room equally, so this group sits
        // at the bar's center, right under the lens menu.
        .child(group(&c).flex_none().child(ask))
        .child(
            div().flex_1().min_w_0().flex().justify_end().child(
                group(&c)
                    .child(zoom_out)
                    .child(level)
                    .child(zoom_in)
                    .child(vertical_separator(&c))
                    .child(fit),
            ),
        )
}

/// How far in from the popover's right edge the scrollbar thumb reaches
/// (gpui-base: 4px inset plus the 8px active thumb). The content keeps an M
/// gap from the thumb, the same as its left padding.
const SCROLLBAR_REACH: f32 = 12.;

/// The theme's Popover: popup surface, radius M, M padding, elevation M,
/// opening above its trigger with the popover gap.
/// Scrolls, with a visible scrollbar, when the window is too short for it.
fn popover(c: &Colors, max_height: Pixels, cx: &mut Context<Canvas>) -> impl IntoElement {
    // The surface is positioned; the content inside it scrolls. Wrapping the
    // positioned element itself in a scrollable would drop its positioning.
    div()
        .absolute()
        .left_0()
        .bottom(len(toolbar::GROUP_HEIGHT + space::S))
        .w(px(360.))
        .max_h(max_height)
        .flex()
        .flex_col()
        .overflow_hidden()
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .rounded(len(radius::M))
        .bg(c.popup)
        .shadow(style::shadow_m(c))
        .text_style(text::S)
        .text_color(c.neutral_10)
        .child(
            div()
                .id("shortcuts-popover")
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .gap(len(space::S))
                .p(len(space::M))
                .pr(len(space::M + SCROLLBAR_REACH))
                .child(div().text_style(text::M).font_weight(weight::MEDIUM).child("Shortcuts"))
                .children(GROUPS.iter().map(|(name, rows)| shortcut_group(name, rows, c)))
                .child(appearance(c, cx))
                .overflow_y_scrollbar(),
        )
}

/// A single-choice Toggle group: toolbar controls with XXS between them,
/// the chosen appearance pressed (neutral-3).
fn appearance(c: &Colors, cx: &mut Context<Canvas>) -> Div {
    let chosen = style::appearance(cx);
    let mut option = |id: &'static str, label: &'static str, path, choice: Appearance| {
        control(id, c, cx, move |_, window, cx| style::choose_appearance(choice, window, cx))
            .flex_1()
            .justify_center()
            .when(chosen == choice, |el| el.bg(c.neutral_3))
            .child(icon(path, c.neutral_10))
            .child(label)
    };
    let options = [
        option("theme-system", "System", ICON_CIRCLE_HALF, Appearance::System),
        option("theme-light", "Light", ICON_SUN, Appearance::Light),
        option("theme-dark", "Dark", ICON_MOON, Appearance::Dark),
    ];
    div()
        .flex()
        .flex_col()
        .gap(len(space::XXS))
        .child(header("Appearance", c))
        .child(div().flex().gap(len(space::XXS)).children(options))
}

fn header(name: &'static str, c: &Colors) -> Div {
    div().text_style(text::XS).font_weight(weight::MEDIUM).text_color(c.neutral_7).child(name)
}

fn shortcut_group(name: &'static str, rows: &[Shortcut], c: &Colors) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(len(space::XXS))
        .child(header(name, c))
        .children(rows.iter().map(|(action, keys)| {
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(len(space::S))
                .child(div().truncate().child(*action))
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .gap(len(space::XXS))
                        .children(keys.iter().map(|key| keycap(*key, c.neutral_3, c))),
                )
        }))
}
