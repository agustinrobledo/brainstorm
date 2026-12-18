use crate::canvas::{Canvas, Export};
use crate::style::{self, Colors, ICON_ARROW_UP_RIGHT, ICON_CARET_DOWN, ICON_CHECK, ICON_PENCIL_SIMPLE, ICON_PLUS, ICON_TRASH, Typography as _, len, space, text, weight};
use crate::toolbar::{CONTROL_HEIGHT, Highlight, MENU_PADDING, MENU_WIDTH, control, icon, menu_heading, menu_row, menu_surface, pressable, row_icon, shortcut};
use crate::top_bar;
use brain_core::{BoardId, TRASH_DAYS};
use gpui::{
    AnyElement, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    MouseButton, ParentElement as _, StatefulInteractiveElement as _, Styled as _, Subscription,
    Window, div, prelude::FluentBuilder as _, px,
};
use gpui_component::input::{Input, InputEvent, InputState};

pub enum Menu {
    Closed,
    Open,
    Renaming { input: Entity<InputState>, _subscription: Subscription },
    ConfirmDelete,
}

impl Menu {
    pub fn renaming(name: String, window: &mut Window, cx: &mut Context<Canvas>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Board name").default_value(name));
        let _subscription = cx.subscribe_in(&input, window, |canvas, _, event: &InputEvent, window, cx| match event {
            InputEvent::PressEnter { .. } | InputEvent::Blur => canvas.finish_renaming_board(window, cx),
            _ => {}
        });
        input.update(cx, |s, cx| {
            s.focus(window, cx);
            let all = 0..s.value().len();
            s.set_selections(vec![(all, false)], cx);
        });
        Self::Renaming { input, _subscription }
    }
}

/// Under the switcher.
const LEFT: f32 = top_bar::SWITCHER_LEFT;
const MAX_WIDTH: f32 = 220.;

fn board_name(canvas: &Canvas) -> String {
    canvas.boards.iter().find(|b| &b.id == canvas.board_id()).map(|b| b.name.clone()).unwrap_or_default()
}

pub fn shown(name: &str) -> String {
    if name.trim().is_empty() { "Untitled board".into() } else { name.to_owned() }
}

pub fn switcher(canvas: &Canvas, cx: &mut Context<Canvas>) -> impl IntoElement {
    let c = style::colors(cx);
    let at = div().flex().h(len(CONTROL_HEIGHT)).max_w(px(MAX_WIDTH));
    if let Menu::Renaming { input, .. } = &canvas.board_menu {
        // Same box as the trigger, so the name stays where it was: the input
        // drops its own padding and height and takes the trigger's line.
        return at.child(
            div()
                .w(px(MAX_WIDTH))
                .h(len(CONTROL_HEIGHT))
                .flex()
                .items_center()
                .px(len(space::XS))
                .py(len(space::XXS))
                .rounded(len(style::RADII.s))
                .bg(c.neutral_3)
                .text_color(c.neutral_10)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    Input::new(input)
                        .appearance(false)
                        .text_style(text::S)
                        .font_weight(weight::MEDIUM)
                        .p_0()
                        .h(len(text::S.line)),
                ),
        );
    }
    let open = matches!(canvas.board_menu, Menu::Open);
    let text = c.neutral_10;
    let trigger = control("board-switcher", &c, cx, |canvas, window, cx| {
        let next = if matches!(canvas.board_menu, Menu::Open) { Menu::Closed } else { Menu::Open };
        canvas.set_board_menu(next, window, cx)
    })
    .when(open, |el| el.bg(c.neutral_3))
    .when(!open, |el| el.text_color(c.page_text))
    .group("board-switcher")
    .min_w_0()
    .child(div().min_w_0().truncate().group_hover("board-switcher", move |s| s.text_color(text)).child(shown(&board_name(canvas))))
    .child(icon(ICON_CARET_DOWN, if open { c.neutral_7 } else { c.page_text.opacity(0.7) }));
    at.child(trigger)
}

pub fn overlay(canvas: &Canvas, cx: &mut Context<Canvas>) -> Option<AnyElement> {
    match canvas.board_menu {
        Menu::Open => Some(menu(canvas, cx).into_any_element()),
        Menu::ConfirmDelete => Some(confirm_delete(canvas, cx).into_any_element()),
        Menu::Closed | Menu::Renaming { .. } => None,
    }
}

pub(crate) fn item(id: impl Into<gpui::ElementId>, c: &Colors, cx: &mut Context<Canvas>, on_click: impl Fn(&mut Canvas, &mut Window, &mut Context<Canvas>) + 'static) -> gpui::Stateful<gpui::Div> {
    menu_row(id, Highlight::Pointer, c)
        .flex()
        .items_center()
        .gap(len(space::XS))
        .p(len(space::XS))
        .on_click(cx.listener(move |canvas, _, window, cx| on_click(canvas, window, cx)))
}

fn menu(canvas: &Canvas, cx: &mut Context<Canvas>) -> impl IntoElement {
    let c = style::colors(cx);
    let current = canvas.board_id().clone();
    let only_one = canvas.boards.len() <= 1;
    let boards: Vec<(BoardId, String)> = canvas.boards.iter().map(|b| (b.id.clone(), shown(&b.name))).collect();
    let mut rows: Vec<AnyElement> = Vec::new();
    for (ix, (id, name)) in boards.into_iter().enumerate() {
        let chosen = id == current;
        let target = id.clone();
        rows.push(
            item(("board", ix), &c, cx, move |canvas, window, cx| {
                canvas.set_board_menu(Menu::Closed, window, cx);
                canvas.switch_board(&target, window, cx);
            })
            .child(div().flex_none().size(len(text::S.size)).when(chosen, |el| el.child(row_icon(ICON_CHECK, c.neutral_10, &c))))
            .child(div().flex_1().min_w_0().truncate().child(name))
            .when(ix < 9, |el| el.child(shortcut(format!("⌘{}", ix + 1), &c).ml(len(space::S))))
            .into_any_element(),
        );
    }
    let separator = div().my(len(space::XXS)).mx(len(space::XS)).border_t_1().border_color(c.neutral_4);
    let new = item("board-new", &c, cx, |canvas, window, cx| {
        canvas.set_board_menu(Menu::Closed, window, cx);
        canvas.new_board(window, cx);
    })
    .child(row_icon(ICON_PLUS, c.neutral_10, &c))
    .child("New board");
    let rename = item("board-rename", &c, cx, |canvas, window, cx| canvas.start_renaming_board(window, cx))
        .child(row_icon(ICON_PENCIL_SIMPLE, c.neutral_10, &c))
        .child("Rename board");
    let separator2 = div().my(len(space::XXS)).mx(len(space::XS)).border_t_1().border_color(c.neutral_4);
    let exports: Vec<AnyElement> = [
        ("export-markdown", Export::Markdown, "Markdown folder…"),
        ("export-png", Export::Png, "PNG image…"),
        ("export-pdf", Export::Pdf, "PDF…"),
    ]
    .into_iter()
    .map(|(id, format, label)| {
        item(id, &c, cx, move |canvas, window, cx| canvas.export(format, window, cx))
            .child(row_icon(ICON_ARROW_UP_RIGHT, c.neutral_10, &c))
            .child(div().flex_1().child(label))
            .into_any_element()
    })
    .collect();
    let delete = if only_one {
        div()
            .flex()
            .items_center()
            .gap(len(space::XS))
            .p(len(space::XS))
            .text_color(c.neutral_6)
            .child(icon(ICON_TRASH, c.neutral_6))
            .child(div().flex_1().child("Delete board…"))
            .child(div().flex_none().ml(len(space::S)).text_style(text::XS).child("Only board"))
            .into_any_element()
    } else {
        item("board-delete", &c, cx, |canvas, window, cx| canvas.set_board_menu(Menu::ConfirmDelete, window, cx))
            .text_color(c.error)
            .child(row_icon(ICON_TRASH, c.error, &c))
            .child(div().flex_1().child("Delete board…"))
            .into_any_element()
    };

    div()
        .absolute()
        .inset_0()
        .occlude()
        .on_mouse_down(MouseButton::Left, cx.listener(|canvas, _, window, cx| canvas.set_board_menu(Menu::Closed, window, cx)))
        .child(crate::toolbar::popover_enter(
            div()
                .absolute()
                .left(px(LEFT))
                .top(len(top_bar::HEIGHT))
                .w(px(MENU_WIDTH))
                .flex()
                .flex_col()
                .p(len(MENU_PADDING))
                .map(|el| menu_surface(el, &c))
                .text_style(text::S)
                .text_color(c.neutral_10)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(menu_heading("Boards", true, &c))
                .children(rows)
                .child(separator)
                .child(new)
                .child(rename)
                .child(delete)
                .child(separator2)
                .child(menu_heading(if canvas.has_selection() { "Export the selection" } else { "Export the board" }, false, &c))
                .children(exports),
            "board-menu-enter",
            // It drops out of the top bar.
            |el, d| el.top(len(top_bar::HEIGHT - d)),
            cx,
        ))
}

fn confirm_delete(canvas: &Canvas, cx: &mut Context<Canvas>) -> impl IntoElement {
    let c = style::colors(cx);
    let name = shown(&board_name(canvas));
    let size = canvas.board_size(canvas.board_id());
    let consequence = match size {
        0 => "The board is empty. This can't be undone.".to_owned(),
        1 => format!("Its 1 node goes to the Trash, where it waits {TRASH_DAYS} days."),
        n => format!("Its {n} nodes go to the Trash, where they wait {TRASH_DAYS} days."),
    };
    let cancel = control("board-delete-cancel", &c, cx, |canvas, window, cx| canvas.set_board_menu(Menu::Closed, window, cx))
        .px(len(space::S))
        .py(len(space::XS))
        .bg(c.neutral_3)
        .child("Cancel");
    let confirm = pressable("board-delete-confirm", &c, cx, |canvas, window, cx| canvas.delete_board(window, cx))
        .px(len(space::S))
        .py(len(space::XS))
        .bg(c.error)
        .text_color(c.on_color_1)
        .child("Delete board");

    div()
        .absolute()
        .inset_0()
        .occlude()
        .flex()
        .items_center()
        .justify_center()
        .bg(c.backdrop)
        .on_mouse_down(MouseButton::Left, cx.listener(|canvas, _, window, cx| canvas.set_board_menu(Menu::Closed, window, cx)))
        .child(
            div()
                .w(px(400.))
                .flex()
                .flex_col()
                .gap(len(space::S))
                .p(len(space::M))
                .rounded(len(style::RADII.m))
                .bg(c.popup)
                .shadow(style::shadow_m(&c))
                .text_color(c.neutral_10)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(div().text_style(text::M).font_weight(weight::MEDIUM).child(format!("Delete “{name}”?")))
                .child(div().text_style(text::S).text_color(c.neutral_7).child(consequence))
                .child(div().mt(len(space::XS)).flex().justify_end().gap(len(space::XS)).child(cancel).child(confirm)),
        )
}
