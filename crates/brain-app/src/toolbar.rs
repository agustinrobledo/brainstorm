//! Pieces of the theme's Toolbar shared by the top and bottom bars, plus the
//! keycap used wherever a shortcut is shown.

use crate::canvas::Canvas;
use crate::style::{self, Colors, Typography as _, len, space, text, weight};
use gpui::{
    AnyView, App, ClickEvent, Context, Div, ElementId, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, Window, div, prelude::FluentBuilder as _, svg,
};
use gpui_component::tooltip::Tooltip;

/// One Body S control with XXS/XS padding.
pub const CONTROL_HEIGHT: f32 = space::XXS * 2. + text::S.line;
/// A toolbar group: XXS padding around one control.
pub const GROUP_HEIGHT: f32 = space::XXS * 2. + CONTROL_HEIGHT;

/// Toolbar group: neutral-1 surface, radius S, XXS padding and gap.
pub fn group(c: &Colors) -> Div {
    div()
        .flex()
        .items_stretch()
        .gap(len(space::XXS))
        .p(len(space::XXS))
        .rounded(len(c.radius.s))
        .bg(c.neutral_1)
}

/// Toolbar control: XXS/XS padding, radius S, Body S medium, neutral-3 on
/// hover, moved down by the press distance while pressed. The press never
/// reaches the canvas.
pub fn control(
    id: impl Into<ElementId>,
    c: &Colors,
    cx: &mut Context<Canvas>,
    on_click: impl Fn(&mut Canvas, &mut Window, &mut Context<Canvas>) + 'static,
) -> Stateful<Div> {
    let hover = c.neutral_3;
    pressable(id, c, cx, on_click).hover(move |el| el.bg(hover))
}

/// A control without the hover fill, for controls that carry their own surface.
pub fn pressable(
    id: impl Into<ElementId>,
    c: &Colors,
    cx: &mut Context<Canvas>,
    on_click: impl Fn(&mut Canvas, &mut Window, &mut Context<Canvas>) + 'static,
) -> Stateful<Div> {
    div()
        .id(id)
        .relative()
        .flex()
        .items_center()
        .gap(len(space::XS))
        .px(len(space::XS))
        .py(len(space::XXS))
        .rounded(len(c.radius.s))
        .text_style(text::S)
        .font_weight(weight::MEDIUM)
        .text_color(c.neutral_10)
        .cursor_pointer()
        .active(|el| el.top(len(1.)))
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            // Also keeps the title bar from turning the press into a window move.
            window.prevent_default();
            cx.stop_propagation();
        })
        .on_click(cx.listener(move |canvas, _: &ClickEvent, window, cx| on_click(canvas, window, cx)))
}

/// A 1em Phosphor icon in `color`.
pub fn icon(path: &'static str, color: gpui::Hsla) -> impl IntoElement {
    svg().path(path).flex_none().size(len(text::S.size)).text_color(color)
}

/// The theme's vertical Separator: XXS wide, painting a 1px leading edge.
pub fn vertical_separator(c: &Colors) -> Div {
    div().flex_none().w(len(space::XXS)).my(len(space::XS)).border_l_1().border_color(c.neutral_4)
}

/// A key or gesture. The theme has no keyboard-key component; this composes
/// its foundations: neutral-3 fill, radius XS, Body XS medium.
pub fn keycap(key: impl Into<SharedString>, fill: gpui::Hsla, c: &Colors) -> Div {
    div()
        .min_w(len(text::XS.line + space::XXS * 2.))
        .flex()
        .justify_center()
        .px(len(space::XXS))
        .rounded(len(c.radius.xs))
        .bg(fill)
        .text_style(text::XS)
        .font_weight(weight::MEDIUM)
        .text_color(c.neutral_10)
        .child(key.into())
}

/// A tooltip for a control: `label`, then `keys` as keycaps. gpui-component's
/// tooltip supplies the placement and motion; the surface is the theme's Popover.
pub fn tooltip(label: &'static str, keys: &'static [&'static str], c: &Colors) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let c = *c;
    move |window, cx| {
        Tooltip::element(move |_, _| {
            div()
                .flex()
                .items_center()
                .gap(len(space::XS))
                .text_style(text::S)
                .text_color(c.neutral_10)
                .child(label)
                .when(!keys.is_empty(), |el| {
                    el.child(div().flex().gap(len(space::XXS)).children(keys.iter().map(|key| keycap(*key, c.neutral_3, &c))))
                })
        })
        .bg(c.popup)
        .border_0()
        .rounded(len(c.radius.s))
        .shadow(style::shadow_m(&c))
        .px(len(space::XS))
        .py(len(space::XXS))
        .build(window, cx)
    }
}

/// The narrowest a menu gets, wide enough for a row's label and its trailing
/// shortcut or note.
pub const MENU_WIDTH: f32 = 240.;

/// The floating text fields, the search palette and the Ask Claude popover:
/// wide enough that an ordinary sentence stays in view.
pub const FIELD_WIDTH: f32 = 520.;

/// The heading over a group of rows in a menu: Body XS medium, muted, lined
/// up with the rows' text. `first` sits closer to the menu's top edge.
pub fn menu_heading(label: &'static str, first: bool, c: &Colors) -> Div {
    div()
        .px(len(space::XS))
        .pt(len(if first { space::XXS } else { space::XS }))
        .pb(len(space::XXS))
        .text_style(text::XS)
        .font_weight(weight::MEDIUM)
        .text_color(c.neutral_6)
        .child(label)
}
