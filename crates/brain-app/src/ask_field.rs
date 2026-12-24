//! The popover that opens on ⌘J: a heading and one field for any question about
//! the selection. Enter asks it, or summarizes the selection when the field is empty.

use crate::bottom_bar;
use crate::canvas::Canvas;
use crate::style::{self, Typography as _, len, space, text};
use crate::toolbar::{FIELD_WIDTH, MENU_PADDING, control, menu_heading, menu_surface, shortcut};
use gpui::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, MouseButton, ParentElement as _,
    Styled as _, Subscription, Window, div, prelude::FluentBuilder as _, px,
};
use gpui_component::input::{Input, InputEvent, InputState};

/// The question field, focused as the menu opens.
pub struct Field {
    pub input: Entity<InputState>,
    _subscription: Subscription,
}

impl Field {
    pub fn new(window: &mut Window, cx: &mut Context<Canvas>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Ask anything, or press Enter to summarize"));
        let _subscription =
            cx.subscribe_in(&input, window, |canvas, _, event: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    canvas.ask_typed_question(window, cx);
                }
            });
        input.update(cx, |s, cx| s.focus(window, cx));
        Self { input, _subscription }
    }
}

pub fn render(field: &Field, organizable: bool, cx: &mut Context<Canvas>) -> impl IntoElement {
    let c = style::colors(cx);
    div()
        .absolute()
        .inset_0()
        .occlude()
        .flex()
        .justify_center()
        .items_end()
        // XS over the dock, as every list over a bar.
        .pb(px(bottom_bar::HEIGHT - space::S + space::XS))
        .on_mouse_down(MouseButton::Left, cx.listener(|canvas, _, window, cx| {
            cx.stop_propagation();
            canvas.close_ask_field(window, cx);
        }))
        .child(
            div()
                .w(px(FIELD_WIDTH))
                .flex()
                .flex_col()
                .p(len(MENU_PADDING))
                .map(|el| menu_surface(el, &c))
                .text_style(text::S)
                .text_color(c.neutral_10)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(menu_heading("Ask Claude", true, &c))
                .child(
                    div()
                        .p(len(space::S))
                        .rounded(len(style::RADII.s))
                        .bg(c.neutral_3)
                        .child(Input::new(&field.input).appearance(false).text_style(text::S)),
                )
                .when(organizable, |el| {
                    el.child(
                        control("organize-by-topic", &c, cx, |canvas, window, cx| canvas.organize(window, cx))
                            .mt(len(space::XXS))
                            .justify_between()
                            .child("Organize by topic")
                            .child(shortcut("⇧⌘J", &c)),
                    )
                })
        )
}
