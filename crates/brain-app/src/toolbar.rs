//! Pieces of the theme's Toolbar shared by the top and bottom bars, plus the
//! way a shortcut is shown everywhere.

use crate::canvas::Canvas;
use crate::style::{self, Colors, Typography as _, len, space, text, weight};
use gpui::{
    AnyView, App, ClickEvent, Context, Div, ElementId, Global, Hsla, InteractiveElement, MouseButton,
    ParentElement as _, Pixels, SharedString, Stateful, StatefulInteractiveElement as _, Styled, Svg, Task, Window, div,
    prelude::FluentBuilder as _, svg,
};
use gpui_component::tooltip::Tooltip;
use std::time::Duration;

/// One Body S control with XXS/XS padding.
pub const CONTROL_HEIGHT: f32 = space::XXS * 2. + text::S.line;
/// A toolbar group: XXS padding around one control.
pub const GROUP_HEIGHT: f32 = space::XXS * 2. + CONTROL_HEIGHT;

/// The dock's controls are the canvas's main tools, a step larger than the rest.
pub const DOCK_CONTROL: f32 = 40.;
pub const DOCK_ICON: f32 = 20.;
/// The dock: XXS padding around one of its controls.
pub const DOCK_HEIGHT: f32 = space::XXS * 2. + DOCK_CONTROL;

/// Toolbar group: a floating bar in the tools' fill, XXS padding and gap.
/// Takes `style::on_tools` colors, as everything inside it does. Its corners
/// are concentric with its controls'.
pub fn group(c: &Colors) -> Div {
    div()
        .flex()
        .items_stretch()
        .gap(len(space::XXS))
        .p(len(space::XXS))
        .rounded(len(style::RADII.s + space::XXS))
        .bg(c.neutral_1)
        .shadow(style::shadow_tools(c))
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
    let el = div()
        .id(id)
        .relative()
        .flex()
        .items_center()
        .gap(len(space::XS))
        .px(len(space::XS))
        .py(len(space::XXS))
        .rounded(len(style::RADII.s))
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
        .on_click(cx.listener(move |canvas, _: &ClickEvent, window, cx| on_click(canvas, window, cx)));
    shares_tooltip_wait(el, cx)
}

/// A 1em Phosphor icon in `color`.
pub fn icon(path: &'static str, color: Hsla) -> Svg {
    svg().path(path).flex_none().size(len(text::S.size)).text_color(color)
}

/// An icon in a menu row: `color` until the row is highlighted.
pub fn row_icon(path: &'static str, color: Hsla, c: &Colors) -> Svg {
    on_row(icon(path, color), color, Highlight::Pointer, c)
}

/// The theme's vertical Separator: XXS wide with a 1px line down its middle,
/// so what stands on either side is equally far from it.
pub fn vertical_separator(c: &Colors) -> Div {
    div().flex_none().self_stretch().w(len(space::XXS)).my(len(space::XS)).flex().justify_center().child(div().w(gpui::px(1.)).bg(c.neutral_4))
}

/// A shortcut, written as macOS menus show one: a single run of key symbols
/// in the secondary text color, such as ⌘1 or ⇧⌘J, at the size of the text
/// beside it. Other platforms spell it out (`keys::label`).
pub fn shortcut(keys: impl Into<SharedString>, c: &Colors) -> Stateful<Div> {
    let keys = keys.into();
    on_row_text(
        SharedString::from(format!("shortcut {keys}")),
        div().flex_none().whitespace_nowrap().font_weight(weight::REGULAR),
        c.neutral_7,
        Highlight::Pointer,
        c,
    )
    .child(crate::keys::label(keys))
}

/// A menu row's trailing note, such as when it happened: Body XS, secondary.
pub fn row_note(note: impl Into<SharedString>, c: &Colors) -> Stateful<Div> {
    // Tabular, so "9m" becomes "10m" without the title beside it reflowing by a sliver.
    on_row_text("row-note", div().flex_none().ml(len(space::S)).text_style(text::XS).font_features(style::tabular()), c.neutral_7, Highlight::Pointer, c).child(note.into())
}

/// How long the pointer rests on a control before its tooltip shows.
pub const TOOLTIP_DELAY: Duration = Duration::from_millis(500);
/// How long after a tooltip closes the next one still shows at once.
pub const TOOLTIP_WARM: Duration = Duration::from_millis(300);

/// Whether a tooltip is up or has only just closed. The first one waits, and
/// from there the pointer reads its way along a bar without waiting again.
#[derive(Default)]
struct Tooltips {
    warm: bool,
    /// Ends `warm`; replaced as each control is left, dropped when a tooltip shows.
    cooling: Option<Task<()>>,
}
impl Global for Tooltips {}

/// The wait before a control's tooltip shows.
pub fn tooltip_delay(cx: &App) -> Duration {
    if cx.try_global::<Tooltips>().is_some_and(|t| t.warm) { Duration::ZERO } else { TOOLTIP_DELAY }
}

fn set_tooltips_warm(warm: bool, cx: &mut App) {
    let was = std::mem::replace(cx.default_global::<Tooltips>(), Tooltips { warm, cooling: None }).warm;
    if was != warm {
        // Each control holds the delay it was drawn with.
        cx.refresh_windows();
    }
}

/// Makes `el`'s tooltip one of the bars' tooltips: once one has shown, the
/// others show at once until `TOOLTIP_WARM` after the pointer leaves. A press
/// ends that, so the tooltip it dismissed does not come straight back.
pub fn shares_tooltip_wait(el: Stateful<Div>, cx: &App) -> Stateful<Div> {
    el.tooltip_show_delay(tooltip_delay(cx))
        .on_mouse_down(MouseButton::Left, |_, _, cx| set_tooltips_warm(false, cx))
        .on_hover(|over, _, cx| {
            if *over || tooltip_delay(cx) == TOOLTIP_DELAY {
                return;
            }
            let cooling = cx.spawn(async move |cx| {
                cx.background_executor().timer(TOOLTIP_WARM).await;
                cx.update(|cx| set_tooltips_warm(false, cx));
            });
            cx.global_mut::<Tooltips>().cooling = Some(cooling);
        })
}

/// A tooltip for a control: `label`, then its shortcut. gpui-component's
/// tooltip supplies the placement and motion; the surface is the theme's Popover.
pub fn tooltip(label: &'static str, keys: Option<&'static str>, c: &Colors) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let c = *c;
    move |window, cx| {
        set_tooltips_warm(true, cx);
        Tooltip::element(move |_, _| {
            div()
                .flex()
                .items_center()
                .gap(len(space::XS))
                .text_style(text::S)
                .text_color(c.neutral_10)
                .child(label)
                .children(keys.map(|keys| shortcut(keys, &c)))
        })
        .bg(c.popup)
        .border_0()
        .rounded(len(style::RADII.s))
        // Its edge shows where it lies over the bar it came from.
        .shadow(style::shadow_tools(&c))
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
pub fn menu_heading(label: impl Into<SharedString>, first: bool, c: &Colors) -> Div {
    div()
        .px(len(space::XS))
        .pt(len(if first { space::XXS } else { space::XS }))
        .pb(len(space::XXS))
        .text_style(text::XS)
        .font_weight(weight::MEDIUM)
        .text_color(c.neutral_6)
        .child(label.into())
}

/// The group a menu row's children follow: highlighted, the row turns them
/// to the accent's text color with it.
pub const MENU_ROW_GROUP: &str = "menu-row";

/// Room between a menu's edge and its rows, so a highlighted first or last
/// row does not crowd the edge.
pub const MENU_PADDING: f32 = space::XS;

/// A menu or popover surface: the popup fill, a hairline edge, radius M and
/// elevation M.
pub fn menu_surface<E: Styled>(el: E, c: &Colors) -> E {
    el.rounded(len(style::RADII.m))
        .bg(c.popup)
        .border_1()
        .border_color(c.neutral_10.opacity(style::HAIRLINE))
        .shadow(style::shadow_m(c))
}

/// A popover out of a bar, as tall as `max_height` allows. The caller places
/// and sizes it; the content inside it scrolls. Wrapping the positioned
/// element itself in a scrollable would drop its positioning.
pub fn popover(c: &Colors, max_height: Pixels) -> Div {
    let el = div()
        .absolute()
        .max_h(max_height)
        .flex()
        .flex_col()
        .overflow_hidden()
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
    menu_surface(el, c).text_style(text::S).font_weight(weight::REGULAR).text_color(c.neutral_10)
}

/// Which row of a menu is highlighted. A menu the keyboard walks keeps one
/// highlighted row that the pointer moves too, as in a macOS menu, so two
/// rows are never lit at once; a menu only the pointer uses lights the row
/// under it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Highlight {
    Pointer,
    Tracked(bool),
}

/// A menu row. Highlighted, it is a pill of the accent with its text in the
/// accent's text color; the menu's XXS padding insets it.
pub fn menu_row(id: impl Into<ElementId>, highlight: Highlight, c: &Colors) -> Stateful<Div> {
    let (accent, on) = (c.color_1, c.on_color_1);
    let row = div().id(id).group(MENU_ROW_GROUP).rounded(len(style::MENU_ROW_RADIUS)).cursor_pointer();
    match highlight {
        Highlight::Tracked(lit) => row.when(lit, |el| el.bg(accent).text_color(on)),
        Highlight::Pointer => row.hover(move |el| el.bg(accent).text_color(on)),
    }
}

/// Colors `el` itself, which an icon or a secondary text in a menu row must:
/// `color`, or the accent's text color while the row is highlighted. For an
/// icon only: a text goes through `on_row_text`.
pub fn on_row<E: InteractiveElement + Styled>(el: E, color: Hsla, highlight: Highlight, c: &Colors) -> E {
    let on = c.on_color_1;
    match highlight {
        Highlight::Tracked(lit) => el.text_color(if lit { on } else { color }),
        Highlight::Pointer => el.text_color(color).group_hover(MENU_ROW_GROUP, move |s| s.text_color(on)),
    }
}

/// `on_row` for a text. gpui fixes a text's color when it lays the text out,
/// before the row's group exists, so a group hover on a text reaches it only
/// through the element's own hover state, which only an element with an id
/// keeps. Without one the text stays `color` on the highlighted fill.
pub fn on_row_text(id: impl Into<ElementId>, el: Div, color: Hsla, highlight: Highlight, c: &Colors) -> Stateful<Div> {
    on_row(el.id(id), color, highlight, c)
}

/// How far a popover travels as it enters, out of the bar that opened it.
const POPOVER_RISE: f32 = 4.;

/// A popover entering: it fades in over `motion::SMALL` while `offset` moves it
/// the last few px out of its bar, called with how far it still has to go.
/// Closing stays instant. Each `id` plays once each time the popover opens,
/// since its state goes when it is no longer drawn.
pub fn popover_enter(
    el: Div,
    id: impl Into<gpui::ElementId>,
    offset: impl Fn(Div, f32) -> Div + 'static,
    cx: &gpui::App,
) -> gpui::AnyElement {
    use gpui::{AnimationExt as _, IntoElement as _};
    if cx.reduce_motion() {
        return el.into_any_element();
    }
    el.with_animation(id, gpui::Animation::new(style::motion::SMALL).with_easing(style::motion::small), move |el, t| {
        offset(el.opacity(t), POPOVER_RISE * (1.0 - t))
    })
    .into_any_element()
}
