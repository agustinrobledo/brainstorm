//! The bottom bar: three toolbar groups floating over the canvas. On the left,
//! Shortcuts opens a popover listing every shortcut, Activity one listing
//! what Claude changed, Inbox one listing what waits for a place and Trash one listing what was deleted; in the center, Ask Claude
//! opens the ask field; on the right, the saved views, the zoom controls, the minimap's switch and
//! Display, whose popover holds the appearance and the background. At most one popover is open
//! (`Canvas::popover`). Presses on the bar never reach the canvas.

use crate::activity;
use crate::align::{Align, Axis};
use crate::boards;
use crate::backdrop::{self, Backdrop};
use crate::camera::Camera;
use crate::canvas::{Canvas, Popover, Thinking};
use crate::inbox;
use crate::views;
use crate::trash;
use brain_core::{Activity, Node, Trashed, View};
use crate::style::{
    self, Appearance, Colors, ICON_CIRCLE_HALF, ICON_CLOCK_COUNTER_CLOCKWISE, ICON_CORNERS_OUT, ICON_KEYBOARD, ICON_MAP_TRIFOLD, ICON_MINUS,
    ICON_MOON, ICON_PLUS, ICON_SPARKLE, ICON_SUN, ICON_TRASH, ICON_TRAY, Typography as _, len, motion, space, text, weight,
};
use crate::top_bar;
use crate::toolbar::{self, MENU_WIDTH, control, group, icon, keycap, menu_heading, pressable, vertical_separator};
use gpui::{
    Animation, AnimationExt as _, Context, Div, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, Pixels, SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, Window, canvas, div, ease_out_quint, linear_color_stop,
    linear_gradient, prelude::FluentBuilder as _, px,
};
use gpui_component::ActiveTheme as _;
use gpui_component::scroll::{Scrollable, ScrollableElement as _};

/// The bar's groups and the S of room around them.
pub const HEIGHT: f32 = space::S * 2. + toolbar::GROUP_HEIGHT;

/// Each press of + or − changes the zoom by this factor.
const ZOOM_STEP: f32 = 1.25;

/// What the user does for a shortcut: press a key, or make a gesture.
#[derive(Clone, Copy)]
enum Input {
    Key(&'static str),
    Gesture(&'static str),
}
use Input::{Gesture, Key};

type Shortcut = (&'static str, &'static [Input]);

const GROUPS: &[(&str, &[Shortcut])] = &[
    (
        "Create",
        &[
            ("New note", &[Gesture("Double-click")]),
            ("Paste a link or image", &[Key("⌘"), Key("V")]),
            ("Add files", &[Gesture("Drop")]),
            ("Quick capture from anywhere", &[Key("⌃"), Key("⌥"), Key("Space")]),
        ],
    ),
    (
        "Edit",
        &[
            ("Edit selected", &[Key("↩")]),
            ("Title to body", &[Key("Tab")]),
            ("Change a block's kind", &[Key("/")]),
            ("Move a block", &[Key("⌘"), Key("⇧"), Key("↑↓")]),
            ("Stop editing", &[Key("Esc")]),
            ("Delete selection", &[Key("⌫")]),
            ("Undo", &[Key("⌘"), Key("Z")]),
            ("Redo", &[Key("⌘"), Key("⇧"), Key("Z")]),
        ],
    ),
    (
        "Select and connect",
        &[
            ("Add to selection", &[Key("⇧"), Gesture("Click")]),
            ("Select an area", &[Gesture("Drag empty space")]),
            ("Select all", &[Key("⌘"), Key("A")]),
            ("Connect two nodes", &[Key("⌘"), Key("L")]),
            ("Link from a note", &[Key("[[Title]]")]),
            ("Label a connection", &[Gesture("Double-click line")]),
            ("Group the selection", &[Key("⌘"), Key("G")]),
            ("Align the selection's edges", &[Key("⌥"), Key("⌘"), Key("←↑↓→")]),
            ("Move without snapping", &[Key("⌃"), Gesture("Drag")]),
        ],
    ),
    (
        "Navigate",
        &[
            ("Search every board", &[Key("⌘"), Key("K")]),
            ("Open the inbox", &[Key("⌘"), Key("I")]),
            ("Show shortcuts", &[Key("⌘"), Key("/")]),
            ("Display settings", &[Key("⌘"), Key(",")]),
            ("Switch board", &[Key("⌘"), Key("1–9")]),
            ("Pan", &[Key("Space"), Gesture("Drag")]),
            ("Zoom", &[Key("⌘"), Gesture("Scroll")]),
            ("Fit everything", &[Key("⌘"), Key("0")]),
            ("Go to a saved view", &[Key("⌥"), Key("1–9")]),
            ("Save the view in a slot", &[Key("⌃"), Key("⌥"), Key("1–9")]),
            ("Step through saved views", &[Key("⌥"), Key("←→")]),
        ],
    ),
    (
        "Claude",
        &[
            ("Ask Claude about the selection", &[Key("⌘"), Key("J")]),
            ("Organize loose notes by topic", &[Key("⌘"), Key("⇧"), Key("J")]),
        ],
    ),
];

/// The Arrange button, shown beside Ask Claude while two or more nodes are
/// selected: whether its menu is open, and how many units it lines up.
pub struct Arrange {
    pub open: bool,
    pub count: usize,
}

/// How far the Ask Claude button rises as it appears.
const ENTER_RISE: f32 = 6.;

/// What the popovers show. At most one is `open`.
pub struct Popovers<'a> {
    pub open: Option<Popover>,
    /// Claude's changes, newest first; listed while Activity is open.
    pub activity: &'a [Activity],
    /// Activity arrived since the list was last open: marks the button.
    pub activity_unseen: bool,
    /// Everything waiting in the inbox, newest first: its count on the button, its list while open.
    pub inbox: &'a [Node],
    /// The saved views, listed above the right group while open.
    pub views: &'a [View],
    /// The view whose name is being edited.
    pub renaming: Option<&'a views::Renaming>,
    /// The Arrange button while two or more nodes are selected.
    pub arrange: Option<Arrange>,
    /// What is in the trash, listed while it is open.
    pub trash: &'a [Trashed],
}

/// `viewport_height` bounds the shortcuts popover to the room between the bars.
/// `ask` is the appearance of the Ask Claude button, or `None` while it is
/// not on the bar: it plays its entrance once per appearance. `thinking`
/// pairs the button with its open ask field, shows it running, and floats a failure above it.
pub fn render(
    popovers: Popovers,
    thinking: &Thinking,
    ask: Option<usize>,
    zoom: f32,
    minimap: bool,
    viewport_height: Pixels,
    cx: &mut Context<Canvas>,
) -> impl IntoElement {
    let c = style::colors(cx);
    let Popovers { open, activity: rows, activity_unseen, inbox: waiting, views: saved, renaming, arrange, trash: deleted } = popovers;
    let shown = |which: Popover| open == Some(which);
    let shortcuts = control("shortcuts", &c, cx, |canvas, _, cx| canvas.toggle_shortcuts(cx))
        .when(shown(Popover::Shortcuts), |el| el.bg(c.neutral_3))
        .child(icon(ICON_KEYBOARD, c.neutral_10))
        .tooltip(toolbar::tooltip("Shortcuts", &["⌘", "/"], &c));
    let mark = div().relative().flex_none().child(icon(ICON_CLOCK_COUNTER_CLOCKWISE, c.neutral_10)).when(activity_unseen, |el| {
        el.child(div().absolute().top(len(-UNSEEN_DOT / 2.)).right(len(-UNSEEN_DOT / 2.)).size(len(UNSEEN_DOT)).rounded_full().bg(c.color_1))
    });
    let activity = control("activity", &c, cx, |canvas, _, cx| canvas.toggle_activity(cx))
        .when(shown(Popover::Activity), |el| el.bg(c.neutral_3))
        .child(mark)
        .child("Activity");

    let count = waiting.len();
    let inbox_button = control("inbox", &c, cx, |canvas, _, cx| canvas.toggle_inbox(cx))
        .when(shown(Popover::Inbox), |el| el.bg(c.neutral_3))
        .child(icon(ICON_TRAY, c.neutral_10))
        .child("Inbox")
        .when(count > 0, |el| {
            el.child(div().text_style(text::XS).text_color(c.neutral_7).font_features(style::tabular()).child(count.to_string()))
        })
        .tooltip(toolbar::tooltip("Inbox", &["⌘", "I"], &c));

    let trash_button = control("trash", &c, cx, |canvas, _, cx| canvas.toggle_trash(cx))
        .when(shown(Popover::Trash), |el| el.bg(c.neutral_3))
        .child(icon(ICON_TRASH, c.neutral_10))
        .child("Trash");

    let running = thinking.is_running();
    let on_click = |canvas: &mut Canvas, window: &mut Window, cx: &mut Context<Canvas>| canvas.toggle_ask_field(window, cx);
    // Inert while running: no hover fill, no pointer.
    let ask_button = if running { pressable("ask-claude", &c, cx, on_click).cursor_default() } else { control("ask-claude", &c, cx, on_click) };
    let mark = div().flex_none().child(icon(ICON_SPARKLE, c.neutral_10));
    let mark = if running {
        mark.with_animation("ask-claude-pulse", motion::pulse(), |el, t| {
            el.opacity(1.0 - (1.0 - style::DIM_OPACITY) * t)
        })
        .into_any_element()
    } else {
        mark.into_any_element()
    };
    let ask_button = ask_button
        .when(matches!(thinking, Thinking::Choosing(_)), |el| el.bg(c.neutral_3))
        .child(mark)
        .child(match thinking {
            Thinking::Running { .. } => "Thinking…",
            Thinking::Organizing { .. } => "Organizing…",
            _ => "Ask Claude",
        })
        .when(!running, |el| {
            el.child(
                div()
                    .flex()
                    .gap(len(space::XXS))
                    .child(keycap("⌘", c.neutral_4, &c))
                    .child(keycap("J", c.neutral_4, &c)),
            )
        });
    let arrange_button = arrange.map(|arrange| {
        let button = control("arrange", &c, cx, |canvas, _, cx| canvas.toggle_arrange(cx))
            .when(arrange.open, |el| el.bg(c.neutral_3))
            .child("Arrange");
        let room = viewport_height - px(top_bar::HEIGHT + toolbar::GROUP_HEIGHT + space::S * 3.);
        let menu = arrange.open.then(|| surface(&c, room, Side::Left).w(px(MENU_WIDTH)).child(arrange_menu(arrange.count, &c, cx)));
        (button, menu)
    });
    let center = ask.map(|appearance| {
        let center = group(&c).flex_none().relative().map(|el| match arrange_button {
            Some((button, menu)) => el.child(button).child(vertical_separator(&c)).children(menu),
            None => el,
        });
        let center = center.child(ask_button);
        if cx.reduce_motion() {
            return center.into_any_element();
        }
        // Keyed by the appearance, so it plays once and a re-render does not restart it.
        center
            .relative()
            .with_animation(
                ("ask-claude-enter", appearance),
                Animation::new(motion::SMALL).with_easing(ease_out_quint()),
                |el, t| el.opacity(t).top(px(ENTER_RISE * (1.0 - t))),
            )
            .into_any_element()
    });
    let failure = match thinking {
        Thinking::Failed(message) => Some(message.clone()),
        _ => None,
    };

    let views_button = control("views", &c, cx, |canvas, window, cx| canvas.toggle_views(window, cx))
        .when(shown(Popover::Views), |el| el.bg(c.neutral_3))
        .child("Views");
    let views_list = shown(Popover::Views).then(|| {
        let room = viewport_height - px(top_bar::HEIGHT + toolbar::GROUP_HEIGHT + space::S * 3.);
        let list = views::list(saved, renaming, &c, cx).id("views-popover").flex_1().min_h_0().overflow_y_scrollbar();
        surface(&c, room, Side::Right).w(px(VIEWS_WIDTH)).child(list)
    });
    let zoom_out = control("zoom-out", &c, cx, |canvas, window, cx| {
        canvas.zoom_by(1.0 / ZOOM_STEP, window, cx)
    })
    .child(icon(ICON_MINUS, c.neutral_10))
    .tooltip(toolbar::tooltip("Zoom out", &[], &c));
    // Fixed width so the group does not shift as the digits change.
    let level = control("zoom-reset", &c, cx, |canvas, window, cx| canvas.reset_zoom(window, cx))
        .w(len(64.))
        .justify_center()
        .child(format!("{:.0}%", zoom * 100.0))
        .tooltip(toolbar::tooltip("Reset zoom", &[], &c));
    let zoom_in =
        control("zoom-in", &c, cx, |canvas, window, cx| canvas.zoom_by(ZOOM_STEP, window, cx))
            .child(icon(ICON_PLUS, c.neutral_10))
            .tooltip(toolbar::tooltip("Zoom in", &[], &c));
    let map = control("minimap", &c, cx, |canvas, _, cx| canvas.toggle_minimap(cx))
        .when(minimap, |el| el.bg(c.neutral_3))
        .child(icon(ICON_MAP_TRIFOLD, c.neutral_10))
        .tooltip(toolbar::tooltip("Minimap", &[], &c));
    let fit = control("fit", &c, cx, |canvas, window, cx| canvas.fit(window, cx))
        .child(icon(ICON_CORNERS_OUT, c.neutral_10))
        .tooltip(toolbar::tooltip("Fit everything", &["⌘", "0"], &c));
    let display = control("display", &c, cx, |canvas, _, cx| canvas.toggle_display(cx))
        .when(shown(Popover::Display), |el| el.bg(c.neutral_3))
        .child(icon(ICON_CIRCLE_HALF, c.neutral_10))
        .tooltip(toolbar::tooltip("Display", &["⌘", ","], &c));
    let display_menu = shown(Popover::Display).then(|| {
        let room = viewport_height - px(top_bar::HEIGHT + toolbar::GROUP_HEIGHT + space::S * 3.);
        surface(&c, room, Side::Right).child(scroll_body("display-popover").child(appearance(&c, cx)).child(backdrops(&c, cx)))
    });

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
            linear_color_stop(c.canvas, 0.5),
            linear_color_stop(c.canvas.opacity(0.), 1.),
        ))
        .flex()
        .items_end()
        .justify_between()
        .child(div().flex_1().min_w_0().flex().justify_start().child({
            // Room between the top bar and a popover's anchor, less an S margin.
            let room = viewport_height - px(top_bar::HEIGHT + toolbar::GROUP_HEIGHT + space::S * 3.);
            group(&c)
                .relative()
                .child(shortcuts)
                .child(activity)
                .child(inbox_button)
                .child(trash_button)
                .when(shown(Popover::Shortcuts), |el| el.child(shortcuts_popover(&c, room)))
                .when(shown(Popover::Activity), |el| {
                    let list = activity::list(rows, &c, cx).id("activity-popover").flex_1().min_h_0().overflow_y_scrollbar();
                    el.child(surface(&c, room, Side::Left).child(list))
                })
                .when(shown(Popover::Inbox), |el| {
                    let list = inbox::list(waiting, &c, cx).id("inbox-popover").flex_1().min_h_0().overflow_y_scrollbar();
                    el.child(surface(&c, room, Side::Left).child(list))
                })
                .when(shown(Popover::Trash), |el| {
                    let list = trash::list(deleted, &c, cx).id("trash-popover").flex_1().min_h_0().overflow_y_scrollbar();
                    el.child(surface(&c, room, Side::Left).child(list))
                })
        }))
        // The side wrappers share the leftover room equally, so this group sits
        // at the bar's center, right under the ask field.
        .children(center)
        // No listeners and no occlusion: presses pass through to the canvas.
        .children(failure.map(|message| {
            div().absolute().bottom(len(HEIGHT)).left_0().right_0().flex().justify_center().child(
                div()
                    .max_w(len(MENU_WIDTH))
                    .truncate()
                    .px(len(space::XS))
                    .py(len(space::XXS))
                    .rounded(len(c.radius.s))
                    .bg(c.popup)
                    .shadow(style::shadow_m(&c))
                    .text_style(text::S)
                    .text_color(c.error)
                    .child(message),
            )
        }))
        .child(
            div().flex_1().min_w_0().flex().justify_end().child(
                group(&c)
                    .relative()
                    .child(views_button)
                    .child(vertical_separator(&c))
                    .child(zoom_out)
                    .child(level)
                    .child(zoom_in)
                    .child(vertical_separator(&c))
                    .child(fit)
                    .child(map)
                    .child(vertical_separator(&c))
                    .child(display)
                    .children(views_list)
                    .children(display_menu),
            ),
        )
}

/// The dot on the Activity button while there is activity not yet looked at.
const UNSEEN_DOT: f32 = 6.;

/// How far in from the popover's right edge the scrollbar thumb reaches
/// (gpui-base: 4px inset plus the 8px active thumb). The content keeps an M
/// gap from the thumb, the same as its left padding.
const SCROLLBAR_REACH: f32 = 12.;

/// Lines up the selection: the six alignments, then even spacing, which
/// needs three or more.
fn arrange_menu(count: usize, c: &Colors, cx: &mut Context<Canvas>) -> Div {
    let keys = |how: Align| match how {
        Align::Left => Some("←"),
        Align::Right => Some("→"),
        Align::Top => Some("↑"),
        Align::Bottom => Some("↓"),
        Align::CenterX | Align::Middle => None,
    };
    let mut menu = div().flex().flex_col().p(len(space::XXS)).child(menu_heading("Align", true, c));
    for (ix, how) in Align::ALL.into_iter().enumerate() {
        menu = menu.child(
            boards::item(("align", ix), c, cx, move |canvas, window, cx| canvas.align_selection(how, window, cx))
                .child(div().flex_1().min_w_0().truncate().child(how.label()))
                .children(keys(how).map(|arrow| {
                    div()
                        .flex_none()
                        .ml(len(space::S))
                        .flex()
                        .gap(len(space::XXS))
                        .child(keycap("⌥", c.neutral_3, c))
                        .child(keycap("⌘", c.neutral_3, c))
                        .child(keycap(arrow, c.neutral_3, c))
                })),
        );
    }
    menu = menu.child(menu_heading("Distribute", false, c));
    for (ix, (axis, label)) in [(Axis::X, "Horizontally"), (Axis::Y, "Vertically")].into_iter().enumerate() {
        menu = menu.child(if count >= 3 {
            boards::item(("distribute", ix), c, cx, move |canvas, window, cx| canvas.distribute_selection(axis, window, cx))
                .child(label)
                .into_any_element()
        } else {
            div()
                .flex()
                .items_center()
                .p(len(space::XS))
                .text_color(c.neutral_6)
                .child(div().flex_1().child(label))
                .child(div().flex_none().ml(len(space::S)).text_style(text::XS).child("Needs 3"))
                .into_any_element()
        });
    }
    menu
}

/// Which edge of its group a popover lines up with.
enum Side {
    Left,
    Right,
}

/// Wide enough for a view's name beside its keys and its two buttons.
const VIEWS_WIDTH: f32 = 300.;
/// Wide enough for the longest action beside its keys on one line.
const SHORTCUTS_WIDTH: f32 = 400.;

/// The theme's Popover: popup surface, radius M, elevation M, opening above
/// its group with the popover gap. Its content scrolls when the window
/// is too short for it.
fn surface(c: &Colors, max_height: Pixels, side: Side) -> Div {
    // The surface is positioned; the content inside it scrolls. Wrapping the
    // positioned element itself in a scrollable would drop its positioning.
    let at = div().absolute();
    let at = match side {
        Side::Left => at.left_0(),
        Side::Right => at.right_0(),
    };
    at
        .bottom(len(toolbar::GROUP_HEIGHT + space::S))
        .w(px(360.))
        .max_h(max_height)
        .flex()
        .flex_col()
        .overflow_hidden()
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .rounded(len(c.radius.m))
        .bg(c.popup)
        .shadow(style::shadow_m(c))
        .text_style(text::S)
        .text_color(c.neutral_10)
}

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
fn shortcuts_popover(c: &Colors, max_height: Pixels) -> impl IntoElement {
    surface(c, max_height, Side::Left).w(px(SHORTCUTS_WIDTH)).child(
        scroll_body("shortcuts-popover")
            .child(div().text_style(text::M).font_weight(weight::MEDIUM).child("Shortcuts"))
            .children(GROUPS.iter().map(|(name, rows)| shortcut_group(name, rows, c))),
    )
}

/// How tall a backdrop's preview is.
const SWATCH_HEIGHT: f32 = 40.;
/// Backdrop tiles in a row of the popover.
const PER_ROW: usize = 3;

/// One tile per backdrop: a live preview of the material over its name, the
/// chosen one ringed in color-1.
fn backdrops(c: &Colors, cx: &mut Context<Canvas>) -> Div {
    let chosen = backdrop::chosen(cx);
    let mode = cx.theme().mode;
    let mut tiles = Backdrop::ALL.into_iter().map(|material| {
        // Each preview as the canvas would look with it, whichever is chosen now.
        let look = style::colors_for(mode, material);
        let preview = canvas(|_, _, _| {}, move |bounds, _, window, _| {
            let camera = Camera { offset: gpui::point(px(-7.), px(-5.)), zoom: 0.5 };
            backdrop::paint(material, &camera, bounds, &look, window);
        })
        .size_full();
        pressable(SharedString::from(material.label()), c, cx, move |_, window, cx| {
            backdrop::choose(material, window, cx);
            cx.notify();
        })
        .flex_1()
        .min_w_0()
        .flex_col()
        .items_stretch()
        .gap(len(space::XXS))
        .p(len(space::XXS))
        .hover(|el| el.bg(c.neutral_3))
        .child(
            div()
                .h(px(SWATCH_HEIGHT))
                .rounded(len(look.radius.s))
                .overflow_hidden()
                .border_1()
                .border_color(c.neutral_4)
                .when(chosen == material, |el| el.shadow(vec![style::ring(c.color_1)]))
                .child(preview),
        )
        .child(div().text_style(text::XS).text_center().truncate().child(material.label()))
    });
    div()
        .flex()
        .flex_col()
        .gap(len(space::XXS))
        .child(header("Background", c))
        .children((0..Backdrop::ALL.len().div_ceil(PER_ROW)).map(|_| {
            div().flex().gap(len(space::XXS)).children(tiles.by_ref().take(PER_ROW))
        }))
}

/// A single-choice Toggle group: toolbar controls with XXS between them,
/// the chosen appearance pressed (neutral-3).
fn appearance(c: &Colors, cx: &mut Context<Canvas>) -> Div {
    let chosen = style::appearance(cx);
    let mut option = |id: &'static str, label: &'static str, path, choice: Appearance| {
        control(id, c, cx, move |_, window, cx| {
            style::choose_appearance(choice, window, cx);
            cx.notify();
        })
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
                .child(div().flex_1().min_w_0().child(*action))
                .child(div().flex_none().flex().items_center().gap(len(space::XXS)).children(keys.iter().map(|input| match input {
                    Input::Key(key) => keycap(*key, c.neutral_3, c),
                    Input::Gesture(gesture) => div().text_style(text::XS).text_color(c.neutral_7).child(*gesture),
                })))
        }))
}
