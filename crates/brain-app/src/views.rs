//! Saved views: named camera positions on a board, one per key from ⌥1 to ⌥9.
//! ⌃⌥ and a digit saves where the window looks into that slot; ⌥← and ⌥→
//! step through them in order, which is how a board is presented. Saving is
//! not ⌥⇧: macOS turns a shifted digit into a symbol that depends on the
//! keyboard layout, while with ⌃ held the digit comes through as itself.

use crate::boards;
use crate::camera::{Camera, World};
use crate::canvas::Canvas;
use crate::style::{Colors, ICON_PENCIL_SIMPLE, ICON_PLUS, ICON_TRASH, Typography as _, len, space, text, weight};
use crate::toolbar::{control, icon, keycap, menu_heading};
use brain_core::{VIEW_SLOTS, View};
use gpui::{
    AppContext as _, Context, Div, Entity, InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, Pixels,
    Size, Styled as _, Subscription, Window, div, point, prelude::FluentBuilder as _, px,
};
use gpui_component::input::{Input, InputEvent, InputState};

/// What the bar shows of the views: their list while it is open.
pub struct Panel<'a> {
    pub views: &'a [View],
    pub open: bool,
    pub renaming: Option<&'a Renaming>,
}

/// The name field of a view being renamed.
pub struct Renaming {
    pub slot: u8,
    pub input: Entity<InputState>,
    _subscription: Subscription,
}

impl Renaming {
    pub fn new(slot: u8, name: String, window: &mut Window, cx: &mut Context<Canvas>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("View name").default_value(name));
        // Enter ends it, not blur: the window losing focus would end the edit mid-word.
        let _subscription = cx.subscribe_in(&input, window, |canvas, _, event: &InputEvent, window, cx| {
            if let InputEvent::PressEnter { .. } = event {
                canvas.finish_renaming_view(window, cx);
            }
        });
        input.update(cx, |s, cx| {
            s.focus(window, cx);
            let all = 0..s.value().len();
            s.set_selections(vec![(all, false)], cx);
        });
        Self { slot, input, _subscription }
    }
}

/// The camera that shows `view` in `viewport`.
pub fn camera_for(view: &View, viewport: Size<Pixels>) -> Camera {
    let mut camera = Camera { offset: point(px(0.), px(0.)), zoom: view.zoom };
    camera.center_on(brain_core::Rect { x: view.x, y: view.y, w: 0., h: 0. }, viewport);
    camera
}

/// A view of what `camera` shows in `viewport`, for `slot`.
pub fn here(slot: u8, name: String, camera: Camera, viewport: Size<Pixels>) -> View {
    let World { x, y } = camera.to_world(point(viewport.width / 2., viewport.height / 2.));
    View { slot, name, x, y, zoom: camera.zoom }
}

/// The first slot no view holds.
pub fn free_slot(views: &[View]) -> Option<u8> {
    (1..=VIEW_SLOTS).find(|slot| views.iter().all(|v| v.slot != *slot))
}

/// The view after `from` in slot order, or before it when `back`, wrapping
/// around. With no `from` it starts at the first view, or the last going back.
pub fn step(views: &[View], from: Option<u8>, back: bool) -> Option<u8> {
    let slots: Vec<u8> = views.iter().map(|v| v.slot).collect();
    let (first, last) = (*slots.first()?, *slots.last()?);
    let Some(from) = from else { return Some(if back { last } else { first }) };
    Some(if back {
        slots.iter().rev().copied().find(|s| *s < from).unwrap_or(last)
    } else {
        slots.iter().copied().find(|s| *s > from).unwrap_or(first)
    })
}

/// The slot a digit key names.
pub fn slot_of_key(key: &str) -> Option<u8> {
    key.parse::<u8>().ok().filter(|n| (1..=VIEW_SLOTS).contains(n))
}

/// The popover's list: each view under its ⌥ key, to jump to, rename or
/// delete, then a row that saves where the window looks.
pub fn list(views: &[View], renaming: Option<&Renaming>, c: &Colors, cx: &mut Context<Canvas>) -> Div {
    let mut list = div().flex().flex_col().p(len(space::XXS)).child(menu_heading("Views", true, c));
    if views.is_empty() {
        list = list.child(
            div()
                .px(len(space::XS))
                .pb(len(space::XS))
                .text_color(c.neutral_7)
                .child("Save where you're looking, then come back to it with ⌥ and its number."),
        );
    }
    for view in views {
        let slot = view.slot;
        let key = div().flex_none().flex().gap(len(space::XXS)).child(keycap("⌥", c.neutral_3, c)).child(keycap(slot.to_string(), c.neutral_3, c));
        if let Some(field) = renaming.filter(|r| r.slot == slot) {
            list = list.child(
                div()
                    .flex()
                    .items_center()
                    .gap(len(space::XS))
                    .p(len(space::XS))
                    .rounded(len(c.radius.s))
                    .bg(c.neutral_3)
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(key)
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&field.input).appearance(false).text_style(text::S).p_0().h(len(text::S.line)),
                        ),
                    ),
            );
            continue;
        }
        let rename = control(("view-rename", slot as usize), c, cx, move |canvas, window, cx| {
            canvas.start_renaming_view(slot, window, cx)
        })
        .p(len(space::XXS))
        .child(icon(ICON_PENCIL_SIMPLE, c.neutral_7));
        let delete = control(("view-delete", slot as usize), c, cx, move |canvas, window, cx| {
            canvas.delete_view(slot, window, cx)
        })
        .p(len(space::XXS))
        .child(icon(ICON_TRASH, c.neutral_7));
        list = list.child(
            boards::item(("view", slot as usize), c, cx, move |canvas, window, cx| canvas.go_to_view(slot, window, cx))
                .py(len(space::XXS))
                .child(key)
                .child(div().flex_1().min_w_0().truncate().child(shown(&view.name, slot)))
                .child(div().flex_none().flex().child(rename).child(delete)),
        );
    }
    let separator = div().my(len(space::XXS)).mx(len(space::XS)).border_t_1().border_color(c.neutral_4);
    let save = match free_slot(views) {
        Some(_) => boards::item("view-save", c, cx, |canvas, window, cx| canvas.save_new_view(window, cx))
            .debug_selector(|| "view-save".into())
            .child(icon(ICON_PLUS, c.neutral_10))
            .child(div().flex_1().child("Save this view"))
            .into_any_element(),
        None => div()
            .flex()
            .items_center()
            .gap(len(space::XS))
            .p(len(space::XS))
            .text_color(c.neutral_6)
            .child(icon(ICON_PLUS, c.neutral_6))
            .child(div().flex_1().child("Save this view"))
            .child(div().flex_none().text_style(text::XS).child("All 9 in use"))
            .into_any_element(),
    };
    list.child(separator).child(save).when(views.len() > 1, |el| {
        el.child(
            div()
                .flex()
                .items_center()
                .gap(len(space::XXS))
                .px(len(space::XS))
                .pt(len(space::XXS))
                .pb(len(space::XS))
                .text_style(text::XS)
                .font_weight(weight::REGULAR)
                .text_color(c.neutral_7)
                .child(keycap("⌥", c.neutral_3, c))
                .child(keycap("←", c.neutral_3, c))
                .child(keycap("→", c.neutral_3, c))
                .child(div().ml(len(space::XXS)).child("steps through them in order")),
        )
    })
}

/// A view's name, or its slot while it has none.
pub fn shown(name: &str, slot: u8) -> String {
    if name.trim().is_empty() { format!("View {slot}") } else { name.to_owned() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::size;

    fn view(slot: u8) -> View {
        View { slot, name: String::new(), x: 0., y: 0., zoom: 1. }
    }

    #[test]
    fn a_saved_view_comes_back_centered_in_a_window_of_another_size() {
        let camera = Camera { offset: point(px(-300.), px(120.)), zoom: 0.75 };
        let saved = here(1, "A".into(), camera, size(px(1000.), px(800.)));
        let back = camera_for(&saved, size(px(1600.), px(900.)));
        assert_eq!(back.zoom, 0.75);
        let middle = camera.to_world(point(px(500.), px(400.)));
        assert_eq!(back.to_screen(middle), point(px(800.), px(450.)));
    }

    #[test]
    fn stepping_goes_through_the_slots_in_order_and_wraps() {
        let views = [view(2), view(5), view(7)];
        assert_eq!(step(&views, None, false), Some(2));
        assert_eq!(step(&views, None, true), Some(7));
        assert_eq!(step(&views, Some(2), false), Some(5));
        assert_eq!(step(&views, Some(7), false), Some(2));
        assert_eq!(step(&views, Some(2), true), Some(7));
        assert_eq!(step(&views, Some(4), false), Some(5), "a deleted view's place still counts");
        assert_eq!(step(&[], None, false), None);
    }

    #[test]
    fn the_free_slot_is_the_lowest_one_left() {
        assert_eq!(free_slot(&[view(1), view(3)]), Some(2));
        assert_eq!(free_slot(&(1..=9).map(view).collect::<Vec<_>>()), None);
    }

    #[test]
    fn digits_one_to_nine_name_slots() {
        assert_eq!(slot_of_key("1"), Some(1));
        assert_eq!(slot_of_key("9"), Some(9));
        assert_eq!(slot_of_key("#"), None);
        assert_eq!(slot_of_key("0"), None);
        assert_eq!(slot_of_key("a"), None);
    }
}
