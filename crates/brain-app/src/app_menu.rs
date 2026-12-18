//! The menu bar where GPUI draws none (Windows, Linux): a button at the start
//! of the top bar opens the menus of `menus::bar`, each command with the
//! shortcut its key binding gives it. Menu names stack on the left; the
//! hovered one's commands show beside them. A submenu becomes a headed group
//! inside its menu, so the menu never cascades more than one level.

use crate::bottom_bar::SCROLLBAR_REACH;
use crate::canvas::Canvas;
use crate::style::{self, Colors, ICON_CARET_RIGHT, ICON_CHECK, ICON_LIST, Typography as _, len, space, text};
use crate::toolbar::{MENU_PADDING, Highlight, control, icon, menu_heading, menu_row, menu_surface, on_row, row_icon, shortcut, tooltip};
use crate::top_bar;
use gpui::{
    Action, AnyElement, Context, FocusHandle, InteractiveElement as _, IntoElement, Keystroke, Menu, MenuItem, MouseButton,
    ParentElement as _, Pixels, SharedString, Size, StatefulInteractiveElement as _, Styled as _, Window, div,
    prelude::FluentBuilder as _, px,
};
use gpui_component::kbd::Kbd;
use gpui_component::scroll::ScrollableElement as _;

/// Whether this platform needs the app's own menu: macOS has its menu bar.
pub const SHOWN: bool = !cfg!(target_os = "macos");

/// Where the button starts: S in from the window's edge, as the bottom bar's
/// groups are.
pub const BUTTON_LEFT: f32 = space::S;
/// One icon with a control's XS padding on each side.
pub const BUTTON_WIDTH: f32 = space::XS * 2. + text::S.size;

/// The menu names: the longest, "Brainstorm", beside a caret.
const NAMES_WIDTH: f32 = 168.;
/// A command and its shortcut on one line, such as "Distribute Horizontally"
/// beside Ctrl+Alt+Shift+H.
const COMMANDS_WIDTH: f32 = 320.;

/// One line in a menu's command list.
pub enum Row {
    Command { name: SharedString, action: Box<dyn Action>, checked: bool, disabled: bool },
    Heading(SharedString),
    Separator,
}

pub struct Panel {
    pub name: SharedString,
    pub rows: Vec<Row>,
}

/// The menus to show, from the menu bar's own. A submenu turns into a
/// separator and a heading over its commands; one that is disabled or empty
/// is left out. Menus the system fills (Services) have nothing to show here.
pub fn panels(bar: Vec<Menu>) -> Vec<Panel> {
    bar.into_iter()
        .filter(|menu| !menu.disabled)
        .map(|menu| {
            let mut rows = Vec::new();
            flatten(menu.items, &mut rows);
            Panel { name: menu.name, rows: tidy(rows) }
        })
        .filter(|panel| !panel.rows.is_empty())
        .collect()
}

fn flatten(items: Vec<MenuItem>, rows: &mut Vec<Row>) {
    for item in items {
        match item {
            MenuItem::Action { name, action, checked, disabled, .. } => rows.push(Row::Command { name, action, checked, disabled }),
            MenuItem::Separator => rows.push(Row::Separator),
            MenuItem::Submenu(menu) if !menu.disabled && !menu.items.is_empty() => {
                rows.push(Row::Separator);
                rows.push(Row::Heading(menu.name));
                flatten(menu.items, rows);
                rows.push(Row::Separator);
            }
            MenuItem::Submenu(_) | MenuItem::SystemMenu(_) => {}
        }
    }
}

/// No separator at either end or right after another.
fn tidy(rows: Vec<Row>) -> Vec<Row> {
    let mut tidy: Vec<Row> = Vec::with_capacity(rows.len());
    for row in rows {
        if matches!(row, Row::Separator) && matches!(tidy.last(), None | Some(Row::Separator)) {
            continue;
        }
        tidy.push(row);
    }
    if matches!(tidy.last(), Some(Row::Separator)) {
        tidy.pop();
    }
    tidy
}

/// The shortcut bound to `action` on the canvas, where the menu's commands
/// land, as this platform writes it: Ctrl+Shift+J on Windows.
fn keys(action: &dyn Action, canvas: &FocusHandle, window: &Window) -> Option<SharedString> {
    let binding = window.highest_precedence_binding_for_action_in(action, canvas)?;
    let key = binding.keystrokes().first()?;
    let stroke = Keystroke { modifiers: *key.modifiers(), key: key.key().to_owned(), key_char: None };
    Some(Kbd::format(&stroke).into())
}

/// The top bar's button that opens the menus.
pub fn button(canvas: &Canvas, cx: &mut Context<Canvas>) -> impl IntoElement {
    let c = style::colors(cx);
    let open = canvas.app_menu.is_some();
    control("app-menu", &c, cx, |canvas, _, cx| {
        canvas.app_menu = if canvas.app_menu.is_some() { None } else { Some(0) };
        cx.notify();
    })
    .flex_none()
    .group("app-menu")
    .when(open, |el| el.bg(c.neutral_3))
    // The page's ink on the page, the fill's on its neutral-3 fill.
    .child(if open {
        icon(ICON_LIST, c.neutral_10)
    } else {
        let ink = c.neutral_10;
        icon(ICON_LIST, c.page_text).group_hover("app-menu", move |s| s.text_color(ink))
    })
    .tooltip(tooltip("Menu", None, &c))
}

/// The open menus, under the button. The command list scrolls when the window
/// is too short for it.
pub fn overlay(canvas: &Canvas, viewport: Size<Pixels>, window: &Window, cx: &mut Context<Canvas>) -> Option<AnyElement> {
    let open = canvas.app_menu?;
    let live = canvas.menu_bar.as_ref()?;
    let c = style::colors(cx);
    let mut panels = panels(crate::menus::bar(live));
    let open = open.min(panels.len().checked_sub(1)?);
    let room = viewport.height - px(top_bar::HEIGHT + space::S);

    let names: Vec<AnyElement> = panels
        .iter()
        .enumerate()
        .map(|(ix, panel)| {
            let lit = ix == open;
            menu_row(("app-menu-name", ix), Highlight::Tracked(lit), &c)
                .flex()
                .items_center()
                .gap(len(space::XS))
                .p(len(space::XS))
                // Pointing at a name shows its commands, as moving along a
                // menu bar does.
                .on_hover(cx.listener(move |canvas, hovered: &bool, _, cx| {
                    if *hovered && canvas.app_menu != Some(ix) {
                        canvas.app_menu = Some(ix);
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(move |canvas, _, _, cx| {
                    canvas.app_menu = Some(ix);
                    cx.notify();
                }))
                .child(div().flex_1().min_w_0().truncate().child(panel.name.clone()))
                .child(on_row(icon(ICON_CARET_RIGHT, c.neutral_7), c.neutral_7, Highlight::Tracked(lit), &c))
                .into_any_element()
        })
        .collect();

    let panel = panels.swap_remove(open);
    // A check column only where a command can be checked, so plain lists
    // keep their names flush with the headings.
    let checks = panel.rows.iter().any(|row| matches!(row, Row::Command { checked: true, .. }));
    let commands: Vec<AnyElement> = panel
        .rows
        .into_iter()
        .enumerate()
        .map(|(ix, row)| match row {
            Row::Separator => separator(&c).into_any_element(),
            Row::Heading(name) => menu_heading(name, false, &c).into_any_element(),
            Row::Command { name, action, checked, disabled } => {
                let keys = keys(action.as_ref(), &canvas.focus, window);
                let check = checks.then(|| {
                    div().flex_none().size(len(text::S.size)).when(checked, |el| el.child(row_icon(ICON_CHECK, c.neutral_10, &c)))
                });
                let line = |el: gpui::Stateful<gpui::Div>| {
                    el.flex().items_center().gap(len(space::XS)).p(len(space::XS)).children(check).child(div().flex_1().min_w_0().truncate().child(name))
                };
                if disabled {
                    line(div().id(("app-menu-command", ix)))
                        .text_color(c.neutral_6)
                        .children(keys.map(|keys| div().flex_none().ml(len(space::S)).whitespace_nowrap().child(keys)))
                        .into_any_element()
                } else {
                    line(menu_row(("app-menu-command", ix), Highlight::Pointer, &c))
                        .children(keys.map(|keys| shortcut(keys, &c).ml(len(space::S))))
                        .on_click(cx.listener(move |canvas, _, window, cx| {
                            canvas.app_menu = None;
                            cx.notify();
                            // Along the focus path, as the menu bar sends it:
                            // Copy reaches the field being typed in.
                            window.dispatch_action(action.boxed_clone(), cx);
                        }))
                        .into_any_element()
                }
            }
        })
        .collect();

    let surface =
        |el: gpui::Div| el.flex().flex_col().map(|el| menu_surface(el, &c)).text_style(text::S).text_color(c.neutral_10);
    Some(
        div()
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|canvas, _, _, cx| {
                    canvas.app_menu = None;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .absolute()
                    .left(px(BUTTON_LEFT))
                    .top(len(top_bar::HEIGHT))
                    .flex()
                    .items_start()
                    .gap(len(space::XXS))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(surface(div()).flex_none().w(px(NAMES_WIDTH)).max_h(room).p(len(MENU_PADDING)).children(names))
                    .child(
                        surface(div())
                            .flex_none()
                            .w(px(COMMANDS_WIDTH))
                            .max_h(room)
                            .overflow_hidden()
                            .child(
                                div()
                                    .id("app-menu-commands")
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .min_h_0()
                                    // The list spans the surface, so its scrollbar
                                    // runs along the surface's edge; the rows keep
                                    // clear of it by as much on either side.
                                    .py(len(MENU_PADDING))
                                    .px(len(SCROLLBAR_REACH))
                                    .overflow_y_scrollbar()
                                    .children(commands),
                            ),
                    ),
            )
            .into_any_element(),
    )
}

fn separator(c: &Colors) -> gpui::Div {
    div().flex_none().my(len(space::XXS)).mx(len(space::XS)).border_t_1().border_color(c.neutral_4)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::menus::{Live, bar};

    fn shape(panel: &Panel) -> Vec<String> {
        panel
            .rows
            .iter()
            .map(|row| match row {
                Row::Command { name, checked, disabled, .. } => {
                    format!("{name}{}{}", if *checked { " ✓" } else { "" }, if *disabled { " (off)" } else { "" })
                }
                Row::Heading(name) => format!("# {name}"),
                Row::Separator => "—".into(),
            })
            .collect()
    }

    fn live() -> Live {
        Live {
            boards: vec!["Ideas".into(), "Work".into()],
            board: Some(1),
            views: vec![(2, "Overview".into())],
            minimap: true,
        }
    }

    #[test]
    fn every_menu_of_the_bar_has_a_panel() {
        let names: Vec<_> = panels(bar(&live())).iter().map(|p| p.name.to_string()).collect();
        assert_eq!(names, ["Brainstorm", "File", "Edit", "View", "Board", "Arrange", "Claude", "Window", "Help"]);
    }

    #[test]
    fn submenus_become_headed_groups() {
        let panels = panels(bar(&live()));
        assert_eq!(
            shape(&panels[1]),
            ["New Note", "Quick Capture", "—", "# Export", "Markdown Folder…", "PNG Image…", "PDF…"]
        );
        let view = shape(&panels[3]);
        assert_eq!(
            view[..17],
            [
                "Zoom In", "Zoom Out", "Actual Size", "Fit All", "—", "Minimap ✓", "—", "Inbox", "Activity", "Trash", "—",
                "Saved Views", "Previous View", "Next View", "—", "# Go to View", "Overview"
            ]
        );
        assert_eq!(view[17..20], ["—", "# Save View", "Slot 1"]);
        assert_eq!(view[20], "Overview");
        assert_eq!(view.len(), 28);
    }

    #[test]
    fn an_empty_submenu_leaves_no_heading() {
        let panels = panels(bar(&Live { views: vec![], ..live() }));
        assert!(!shape(&panels[3]).contains(&"# Go to View".to_owned()));
    }

    #[test]
    fn the_open_board_is_checked_and_the_last_cannot_go() {
        let panels = panels(bar(&Live { boards: vec!["Only".into()], board: Some(0), ..live() }));
        assert_eq!(shape(&panels[4]), ["Only ✓", "—", "New Board", "Rename Board…", "Delete Board… (off)"]);
    }
}
