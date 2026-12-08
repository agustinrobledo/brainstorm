//! The menu that opens on ⌘J: one row per lens, each with the digit that picks it.

use crate::boards::item;
use crate::bottom_bar;
use crate::canvas::Canvas;
use crate::style::{self, Typography as _, len, radius, space, text};
use crate::think::Lens;
use crate::toolbar::{MENU_WIDTH, keycap, menu_heading};
use gpui::{
    Context, InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, Styled as _, div, px,
};

pub fn render(cx: &mut Context<Canvas>) -> impl IntoElement {
    let c = style::colors(cx);
    let rows: Vec<_> = Lens::ALL
        .into_iter()
        .enumerate()
        .map(|(ix, lens)| {
            item(("lens", ix), &c, cx, move |canvas, window, cx| canvas.think(lens, window, cx))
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
        .on_mouse_down(MouseButton::Left, cx.listener(|canvas, _, _, cx| {
            cx.stop_propagation();
            canvas.close_lens_menu(cx);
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
                .child(menu_heading("Pensar con Claude", true, &c))
                .children(rows),
        )
}
