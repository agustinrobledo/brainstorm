//! What floats over the canvas's bottom edge. In the center, the dock: the
//! tools and Ask Claude, with Arrange beside it while there is something to
//! line up. On the right, the view controls: the saved views, the zoom, fit
//! and the minimap's switch. Presses on them never reach the canvas.

use crate::align::{Align, Axis};
use crate::boards;
use crate::canvas::{Canvas, Popover, Thinking};
use crate::style::{
    self, Colors, ICON_CORNERS_OUT, ICON_MAP_TRIFOLD, ICON_MINUS, ICON_PLUS, ICON_SPARKLE, Typography as _, len, motion, space, text,
};
use crate::toolbar::{self, DOCK_CONTROL, DOCK_HEIGHT, DOCK_ICON, GROUP_HEIGHT, MENU_WIDTH, control, group, icon, menu_heading, pressable, shortcut, vertical_separator};
use crate::tools::{self, Tool};
use crate::top_bar;
use crate::views;
use brain_core::{Form, View};
use gpui::{
    AnimationExt as _, Context, Div, InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Size,
    StatefulInteractiveElement as _, Styled as _, Window, div, prelude::FluentBuilder as _, px, relative,
};
use gpui_component::scroll::ScrollableElement as _;

/// The dock and the S of room around it.
pub const HEIGHT: f32 = space::S * 2. + DOCK_HEIGHT;

/// Each press of + or − changes the zoom by this factor.
pub const ZOOM_STEP: f32 = 1.25;

/// The Arrange button, shown beside Ask Claude while two or more nodes are
/// selected: whether its menu is open, and how many units it lines up.
pub struct Arrange {
    pub open: bool,
    pub count: usize,
}

/// What the bar shows.
pub struct Shows<'a> {
    /// The open popover: Views and Shapes open here.
    pub popover: Option<Popover>,
    pub tool: Tool,
    /// The form the shape button makes.
    pub last_form: Form,
    pub thinking: &'a Thinking,
    /// Whether Ask Claude has something to ask about, or is at work on it.
    pub ask_ready: bool,
    /// The saved views, listed above their button while open.
    pub views: &'a [View],
    /// The view whose name is being edited.
    pub renaming: Option<&'a views::Renaming>,
    /// The Arrange button while two or more nodes are selected.
    pub arrange: Option<Arrange>,
    pub zoom: f32,
    pub minimap: bool,
}

/// Narrower than this, Ask Claude drops its shortcut.
const COMPACT_BELOW: f32 = 960.;
/// Narrower than this, the view controls leave no room beside the dock and
/// Arrange stands over its right end instead.
const ARRANGE_BESIDE_FROM: f32 = 1270.;

/// `viewport`'s height bounds the popovers to the room between the bars.
pub fn render(shows: Shows, viewport: Size<Pixels>, cx: &mut Context<Canvas>) -> impl IntoElement {
    let c = style::colors(cx);
    let t = style::on_tools(&c);
    let compact = viewport.width < px(COMPACT_BELOW);
    // Room between the top bar and a popover's anchor, less an S margin.
    let room = viewport.height - px(top_bar::HEIGHT + GROUP_HEIGHT + space::S * 3.);
    // Over Arrange, where that stands over the dock.
    let failure_bottom = HEIGHT + if shows.arrange.is_some() && viewport.width < px(ARRANGE_BESIDE_FROM) { DOCK_HEIGHT + space::XS } else { 0. };
    let failure = match shows.thinking {
        Thinking::Failed(message) => Some(message.clone()),
        _ => None,
    };

    let dock = group(&t)
        .occlude()
        .children(tools::render(shows.tool, shows.last_form, shows.popover == Some(Popover::Shapes), &t, cx))
        .child(vertical_separator(&t))
        .child(ask_button(shows.thinking, shows.ask_ready, compact, &t, cx));
    // Beside the dock and out of its flow, so nothing in the dock moves as
    // the selection grows.
    let beside = viewport.width >= px(ARRANGE_BESIDE_FROM);
    let arrange = shows.arrange.as_ref().map(|arrange| {
        let menu = arrange.open.then(|| {
            let room = room - px(DOCK_HEIGHT - GROUP_HEIGHT);
            let room = if beside { room } else { room - px(DOCK_HEIGHT + space::XS) };
            let rows = arrange_menu(arrange.count, &c, cx).id("arrange-menu").flex_1().min_h_0().overflow_y_scroll();
            let menu = toolbar::popover(&c, room).left_0().w(px(MENU_WIDTH)).child(rows);
            toolbar::popover_enter(menu, "arrange-enter", |el, d| el.bottom(len(DOCK_HEIGHT + space::XS - d)), cx)
        });
        let button = control("arrange", &t, cx, |canvas, _, cx| canvas.toggle_arrange(cx))
            .debug_selector(|| "arrange-button".into())
            // As tall as the dock it stands beside.
            .h(len(DOCK_CONTROL))
            .when(arrange.open, |el| el.bg(t.neutral_3))
            .child("Arrange");
        group(&t)
            .absolute()
            .map(|el| if beside {
                el.left(relative(1.)).ml(len(space::XS)).bottom_0()
            } else {
                el.right_0().bottom(len(DOCK_HEIGHT + space::XS))
            })
            .occlude()
            .child(button)
            .children(menu)
    });

    // Spans the bottom edge with no fill: cards pass under it, and its groups have fills.
    // It has no listeners, so presses between the groups still reach the canvas.
    div()
        .absolute()
        .bottom_0()
        .left_0()
        .right_0()
        .p(len(space::S))
        .flex()
        .items_end()
        .gap(len(space::XS))
        // The sides share the leftover room equally, so the dock sits at the
        // window's center, right under the ask field. The right one goes no
        // narrower than its group: short of room, the dock shifts instead of
        // sliding under it.
        .child(div().flex_1())
        .child(div().relative().flex_none().child(dock).children(arrange))
        // No occlusion: presses pass through to the canvas.
        .children(failure.map(|message| {
            div().absolute().bottom(len(failure_bottom)).left_0().right_0().flex().justify_center().child(
                div()
                    .id("failure")
                    .debug_selector(|| "failure".into())
                    // It stays while it is being read.
                    .on_hover(cx.listener(|canvas, over: &bool, window, cx| canvas.hold_failure(*over, window, cx)))
                    // What went wrong is in the message's end as often as its start.
                    .max_w(len(toolbar::FIELD_WIDTH))
                    .line_clamp(3)
                    .px(len(space::XS))
                    .py(len(space::XXS))
                    .rounded(len(style::RADII.s))
                    .bg(c.popup)
                    .shadow(style::shadow_m(&c))
                    .text_style(text::S)
                    .text_color(c.error)
                    .child(message),
            )
        }))
        .child(div().flex_1().flex().justify_end().child(view_controls(&shows, room, &c, &t, cx)))
}

/// Ask Claude, the dock's last button. It is always there: muted while
/// nothing is selected to ask about, inert while Claude works.
fn ask_button(thinking: &Thinking, ready: bool, compact: bool, t: &Colors, cx: &mut Context<Canvas>) -> impl IntoElement + use<> {
    let running = thinking.is_running();
    let on_click = |canvas: &mut Canvas, window: &mut Window, cx: &mut Context<Canvas>| canvas.toggle_ask_field(window, cx);
    let live = ready && !running;
    let button = if live {
        control("ask-claude", t, cx, on_click)
    } else {
        // It does nothing now, so it does not give under a press either.
        pressable("ask-claude", t, cx, on_click).cursor_default().active(|el| el.top(len(0.)))
    };
    let ink = if ready { t.neutral_10 } else { t.neutral_7 };
    let mark = div().flex_none().child(icon(ICON_SPARKLE, ink).size(len(DOCK_ICON)));
    let mark = if running {
        mark.with_animation("ask-claude-pulse", motion::pulse(), |el, t| el.opacity(1.0 - (1.0 - style::PULSE_OPACITY) * t)).into_any_element()
    } else {
        mark.into_any_element()
    };
    // Every label in one column, the others with no height and unseen, so the
    // button is as wide as its widest state in each of them.
    let shown = match thinking {
        Thinking::Running { .. } => "Thinking…",
        Thinking::Organizing { .. } => "Organizing…",
        _ => "Ask Claude",
    };
    let labels = ["Ask Claude", "Thinking…", "Organizing…"].map(|label| {
        div().whitespace_nowrap().when(label != shown, |el| el.h_0().overflow_hidden().opacity(0.)).child(label)
    });
    button
        .debug_selector(|| "ask-claude-button".into())
        .h(len(DOCK_CONTROL))
        .text_color(ink)
        .when(matches!(thinking, Thinking::Choosing(_)), |el| el.bg(t.neutral_3))
        .when(!ready, |el| el.tooltip(toolbar::tooltip("Select something to ask Claude about it", None, t)))
        .child(mark)
        .child(div().flex().flex_col().children(labels))
        // Kept, unseen, while Claude works, so the button keeps its width.
        .when(!compact, |el| el.child(shortcut("⌘J", t).when(running, |el| el.opacity(0.))))
}

fn view_controls(shows: &Shows, room: Pixels, c: &Colors, t: &Colors, cx: &mut Context<Canvas>) -> Div {
    let views_open = shows.popover == Some(Popover::Views);
    let views_button = control("views", t, cx, |canvas, window, cx| canvas.toggle_views(window, cx))
        .debug_selector(|| "views-button".into())
        .when(views_open, |el| el.bg(t.neutral_3))
        .child("Views");
    let views_list = views_open.then(|| {
        let list = views::list(shows.views, shows.renaming, c, cx).id("views-popover").flex_1().min_h_0().overflow_y_scrollbar();
        let list = toolbar::popover(c, room).right_0().w(px(VIEWS_WIDTH)).child(list);
        toolbar::popover_enter(list, "views-enter", |el, d| el.bottom(len(GROUP_HEIGHT + space::XS - d)), cx)
    });
    let zoom_out = control("zoom-out", t, cx, |canvas, window, cx| canvas.zoom_by(1.0 / ZOOM_STEP, window, cx))
        .child(icon(ICON_MINUS, t.neutral_10))
        .tooltip(toolbar::tooltip("Zoom out", Some("⌘-"), t));
    // Fixed width so the group does not shift as the digits change.
    let level = control("zoom-reset", t, cx, |canvas, window, cx| canvas.reset_zoom(window, cx))
        .w(len(LEVEL_WIDTH))
        .px(len(0.))
        .justify_center()
        .font_features(style::tabular())
        .child(format!("{:.0}%", shows.zoom * 100.0))
        .tooltip(toolbar::tooltip("Reset zoom", None, t));
    let zoom_in = control("zoom-in", t, cx, |canvas, window, cx| canvas.zoom_by(ZOOM_STEP, window, cx))
        .child(icon(ICON_PLUS, t.neutral_10))
        .tooltip(toolbar::tooltip("Zoom in", Some("⌘="), t));
    let fit = control("fit", t, cx, |canvas, window, cx| canvas.fit(window, cx))
        .child(icon(ICON_CORNERS_OUT, t.neutral_10))
        .tooltip(toolbar::tooltip("Fit everything", Some("⌘0"), t));
    let map = control("minimap", t, cx, |canvas, _, cx| canvas.toggle_minimap(cx))
        .when(shows.minimap, |el| el.bg(t.neutral_3))
        .child(icon(ICON_MAP_TRIFOLD, t.neutral_10))
        .tooltip(toolbar::tooltip("Minimap", None, t));
    group(t)
        .relative()
        .flex_none()
        .occlude()
        .child(views_button)
        .child(vertical_separator(t))
        .child(zoom_out)
        .child(level)
        .child(zoom_in)
        .child(vertical_separator(t))
        .child(fit)
        .child(map)
        .children(views_list)
}

/// Room for "400%".
const LEVEL_WIDTH: f32 = 52.;
/// Wide enough for a view's name beside its keys and its two buttons.
const VIEWS_WIDTH: f32 = 300.;

/// Lines up the selection: the six alignments, then even spacing, which
/// needs three or more.
fn arrange_menu(count: usize, c: &Colors, cx: &mut Context<Canvas>) -> Div {
    let keys = |how: Align| match how {
        Align::Left => Some("⌥⌘←"),
        Align::Right => Some("⌥⌘→"),
        Align::Top => Some("⌥⌘↑"),
        Align::Bottom => Some("⌥⌘↓"),
        Align::CenterX | Align::Middle => None,
    };
    let mut menu = div().flex().flex_col().p(len(toolbar::MENU_PADDING)).child(menu_heading("Align", true, c));
    for (ix, how) in Align::ALL.into_iter().enumerate() {
        menu = menu.child(
            boards::item(("align", ix), c, cx, move |canvas, window, cx| canvas.align_selection(how, window, cx))
                .child(div().flex_1().min_w_0().truncate().child(how.label()))
                .children(keys(how).map(|keys| shortcut(keys, c).ml(len(space::S)))),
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
