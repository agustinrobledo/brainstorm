//! The menu that opens on ⌘J: a field for any question, and one row per lens
//! as a suggestion, each with the digit that picks it while the field is empty.

use crate::boards::item;
use crate::bottom_bar;
use crate::canvas::Canvas;
use crate::style::{self, Typography as _, len, radius, space, text};
use crate::think::{Lens, Question};
use crate::toolbar::{MENU_WIDTH, keycap, menu_heading};
use gpui::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, MouseButton, ParentElement as _,
    Styled as _, Subscription, Window, div, px,
};
use gpui_component::input::{Input, InputEvent, InputState};

/// The question field, focused as the menu opens.
pub struct Field {
    pub input: Entity<InputState>,
    _subscription: Subscription,
}

impl Field {
    pub fn new(window: &mut Window, cx: &mut Context<Canvas>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Ask anything about this…"));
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

pub fn render(field: &Field, cx: &mut Context<Canvas>) -> impl IntoElement {
    let c = style::colors(cx);
    let rows: Vec<_> = Lens::ALL
        .into_iter()
        .enumerate()
        .map(|(ix, lens)| {
            item(("lens", ix), &c, cx, move |canvas, window, cx| canvas.think(Question::Lens(lens), window, cx))
                .child(div().flex_1().child(lens.label()))
                .child(keycap((ix + 1).to_string(), c.neutral_3, &c))
        })
        .collect();

    div()
        .absolute()
        .inset_0()
        .occlude()
        .flex()
        .justify_center()
        .items_end()
        .pb(px(bottom_bar::HEIGHT))
        .on_mouse_down(MouseButton::Left, cx.listener(|canvas, _, window, cx| {
            cx.stop_propagation();
            canvas.close_lens_menu(window, cx);
        }))
        .child(
            div()
                .w(px(MENU_WIDTH))
                .flex()
                .flex_col()
                .p(len(space::XXS))
                .rounded(len(radius::S))
                .bg(c.popup)
                .shadow(style::shadow_m(&c))
                .text_style(text::S)
                .text_color(c.neutral_10)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(menu_heading("Ask Claude", true, &c))
                .child(
                    div()
                        .p(len(space::S))
                        .rounded(len(radius::S))
                        .bg(c.neutral_3)
                        .child(Input::new(&field.input).appearance(false).text_style(text::S)),
                )
                .children(rows),
        )
}
