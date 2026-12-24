//! The trays at the right end of the title bar: Inbox, what waits for a place;
//! Activity, what Claude changed; Trash, what was deleted; and Settings, which
//! opens its dialog. Each list drops out of its button's bar, as does the list
//! of every shortcut (Help ▸ Keyboard Shortcuts). At most one is open
//! (`Canvas::popover`).

use crate::canvas::{Canvas, Popover};
use crate::style::{
    self, Colors, ICON_CLOCK_COUNTER_CLOCKWISE, ICON_SLIDERS, ICON_TRASH, ICON_TRAY, Typography as _, len, space, text, weight,
};
use crate::toolbar::{self, CONTROL_HEIGHT, group, icon, pressable, shortcut, vertical_separator};
use crate::{activity, inbox, top_bar, trash};
use gpui::{
    AnyElement, Context, Div, InteractiveElement as _, ParentElement as _, Pixels, Size, Stateful,
    StatefulInteractiveElement as _, Styled as _, Window, div, prelude::FluentBuilder as _, px,
};
use gpui_component::scroll::{Scrollable, ScrollableElement as _};

/// An action and the keys or gesture that do it, written as macOS writes shortcuts.
type Shortcut = (&'static str, &'static str);

const GROUPS: &[(&str, &[Shortcut])] = &[
    (
        "Create",
        &[
            ("New note", "⌘N"),
            ("Note tool, then click or drag", "N"),
            ("Rectangle, rounded, ellipse, diamond", "R U O D"),
            ("Connector tool", "C"),
            ("Back to select", "V"),
            ("New note right here", "Double-click"),
            ("Paste a link or image", "⌘V"),
            ("Add files", "Drop"),
            ("Quick capture from anywhere", "⌃⌥Space"),
        ],
    ),
    (
        "Edit",
        &[
            ("Edit selected", "↩"),
            ("Title to body", "⇥"),
            ("Change a block's kind", "/"),
            ("Move a block", "⇧⌘↑↓"),
            ("Stop editing", "⎋"),
            ("Delete selection", "⌫"),
            ("Undo", "⌘Z"),
            ("Redo", "⇧⌘Z"),
        ],
    ),
    (
        "Select and connect",
        &[
            ("Add to selection", "⇧-click"),
            ("Select an area", "Drag empty space"),
            ("Select all", "⌘A"),
            ("Connect two nodes", "⌘L"),
            ("Link from a note", "[[Title]]"),
            ("Label a connection", "Double-click line"),
            ("Group the selection", "⌘G"),
            ("Align the selection's edges", "⌥⌘←↑↓→"),
            ("Move without snapping", "⌃-drag"),
        ],
    ),
    (
        "Navigate",
        &[
            ("Search every board", "⌘K"),
            ("Open the inbox", "⌘I"),
            ("Show shortcuts", "⌘/"),
            ("Settings", "⌘,"),
            ("Switch board", "⌘1–9"),
            ("Pan", "Space-drag"),
            ("Zoom", "⌘-scroll"),
            ("Zoom in", "⌘="),
            ("Zoom out", "⌘-"),
            ("Fit everything", "⌘0"),
            ("Go to a saved view", "⌥1–9"),
            ("Save the view in a slot", "⌃⌥1–9"),
            ("Step through saved views", "⌥←→"),
        ],
    ),
    (
        "Claude",
        &[
            ("Ask Claude about the selection", "⌘J"),
            ("Organize loose notes by topic", "⇧⌘J"),
        ],
    ),
];

/// Four square controls and a separator, edge to edge.
pub const WIDTH: f32 = CONTROL_HEIGHT * 4. + space::XXS;
/// Room between a button's edge and its fill. The buttons touch, so the
/// pointer never falls between two of them; this keeps their fills apart.
const FILL_INSET: f32 = 3.;
/// How wide the lists are.
const LIST_WIDTH: f32 = 400.;

fn tray(
    id: &'static str,
    label: &'static str,
    keys: Option<&'static str>,
    open: bool,
    c: &Colors,
    cx: &mut Context<Canvas>,
    mark: Div,
    on_click: impl Fn(&mut Canvas, &mut Window, &mut Context<Canvas>) + 'static,
) -> Stateful<Div> {
    let hover = c.neutral_3;
    pressable(id, c, cx, on_click)
        .group(id)
        .debug_selector(move || format!("{id}-button"))
        .size(len(CONTROL_HEIGHT))
        .p(len(FILL_INSET))
        .child(
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .rounded(len(style::RADII.s - FILL_INSET))
                .when(open, |el| el.bg(hover))
                .group_hover(id, move |el| el.bg(hover))
                .child(mark),
        )
        // Open, its list is where the tooltip would be.
        .when(!open, |el| el.tooltip(toolbar::tooltip(label, keys, c)))
}

/// A dot on the corner of an icon: something there has not been looked at.
fn dotted(path: &'static str, on: bool, c: &Colors) -> Div {
    div().relative().flex_none().child(icon(path, c.neutral_10)).when(on, |el| {
        el.child(div().absolute().top(len(-UNSEEN_DOT / 2.)).right(len(-UNSEEN_DOT / 2.)).size(len(UNSEEN_DOT)).rounded_full().bg(c.color_1))
    })
}

/// How many things wait in the inbox, on its icon's corner. It rides on the
/// icon, as the dots do, so it moves nothing beside it as items arrive.
fn badge(count: usize, c: &Colors) -> Div {
    div()
        .absolute()
        .top(len(-COUNT_BADGE / 2.))
        .left(len(text::S.size - COUNT_BADGE / 2.))
        .h(len(COUNT_BADGE))
        .min_w(len(COUNT_BADGE))
        .px(len(space::XXS / 2.))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(c.color_1)
        .text_color(c.on_color_1)
        .text_size(len(COUNT_BADGE * 0.72))
        .line_height(len(COUNT_BADGE))
        .font_weight(weight::MEDIUM)
        .font_features(style::tabular())
        .child(if count > 99 { "99+".to_owned() } else { count.to_string() })
}

/// The buttons, for the title bar to place: a bar as tall as the search field
/// beside it and with its corners, so the two share one line.
pub fn buttons(canvas: &Canvas, cx: &mut Context<Canvas>) -> Div {
    let c = style::on_tools(&style::colors(cx));
    let open = |which: Popover| canvas.popover == Some(which);
    let count = canvas.inbox.len();
    let update_waiting = matches!(crate::updater::state(cx).0, crate::updater::Update::Available(_) | crate::updater::Update::Ready(_));
    let bounds = canvas.trays_bounds.clone();
    group(&c)
        .relative()
        .flex_none()
        .p(len(0.))
        .gap(len(0.))
        .rounded(len(style::RADII.s))
        .child(gpui::canvas(move |b, _, _| bounds.set(b), |_, _, _, _| {}).absolute().inset_0())
        .child(
            tray("inbox", "Inbox", Some("⌘I"), open(Popover::Inbox), &c, cx, dotted(ICON_TRAY, false, &c).when(count > 0, |el| el.child(badge(count, &c))), |canvas, _, cx| canvas.toggle_inbox(cx)),
        )
        .child(
            tray("activity", "Activity", None, open(Popover::Activity), &c, cx, dotted(ICON_CLOCK_COUNTER_CLOCKWISE, canvas.activity_unseen, &c), |canvas, _, cx| canvas.toggle_activity(cx)),
        )
        .child(
            tray("trash", "Trash", None, open(Popover::Trash), &c, cx, dotted(ICON_TRASH, false, &c), |canvas, _, cx| canvas.toggle_trash(cx)),
        )
        .child(vertical_separator(&c))
        .child(
            tray("settings", "Settings", Some("⌘,"), false, &c, cx, dotted(ICON_SLIDERS, update_waiting, &c), |canvas, _, cx| canvas.toggle_settings(cx)),
        )
}

/// The open list, under the trays. Its content scrolls when the window is too
/// short for it.
pub fn overlay(canvas: &Canvas, viewport: Size<Pixels>, cx: &mut Context<Canvas>) -> Option<AnyElement> {
    let c = style::colors(cx);
    let scrolling = |list: Div, id: &'static str| list.id(id).flex_1().min_h_0().overflow_y_scrollbar();
    let (body, enter) = match canvas.popover? {
        Popover::Inbox => (scrolling(inbox::list(&canvas.inbox, &c, cx), "inbox-popover"), "inbox-enter"),
        Popover::Activity => (scrolling(activity::list(&canvas.activity_rows, &c, cx), "activity-popover"), "activity-enter"),
        Popover::Trash => (scrolling(trash::list(&canvas.trash, &c, cx), "trash-popover"), "trash-enter"),
        Popover::Shortcuts => (shortcuts(&c), "shortcuts-enter"),
        Popover::Views | Popover::Shapes => return None,
    };
    let list = toolbar::popover(&c, viewport.height - px(top_bar::HEIGHT + space::S)).w(px(LIST_WIDTH)).right(viewport.width - canvas.trays_bounds.get().right()).child(body);
    Some(toolbar::popover_enter(list, enter, |el, d| el.top(len(top_bar::HEIGHT - d)), cx))
}

/// The inbox count's badge: as tall as it is at least wide.
const COUNT_BADGE: f32 = 14.0;
const UNSEEN_DOT: f32 = 6.;

/// How far in from the popover's right edge the scrollbar thumb reaches
/// (gpui-base: 4px inset plus the 8px active thumb). The content keeps an M
/// gap from the thumb, the same as its left padding.
pub const SCROLLBAR_REACH: f32 = 12.;

/// The scrolling content of a popover: S between its parts, M padding and a
/// visible scrollbar.
fn scroll_body(id: &'static str) -> Scrollable<Stateful<Div>> {
    div()
        .id(id)
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .gap(len(space::S))
        .p(len(space::M))
        .pr(len(space::M + SCROLLBAR_REACH))
        .overflow_y_scrollbar()
}

/// Every shortcut.
fn shortcuts(c: &Colors) -> Scrollable<Stateful<Div>> {
    scroll_body("shortcuts-popover")
        .child(div().text_style(text::M).font_weight(weight::MEDIUM).child("Shortcuts"))
        .children(GROUPS.iter().map(|(name, rows)| shortcut_group(name, rows, c)))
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
                .child(div().flex_1().min_w_0().child(*action))
                .child(shortcut(*keys, c))
        }))
}
