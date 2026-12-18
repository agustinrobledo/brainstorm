//! The tool rail on the canvas's left edge: what a press on the canvas does.

use crate::canvas::{Canvas, Popover};
use crate::style::{Colors, ICON_ARROW_UP_RIGHT, ICON_CARET_RIGHT, ICON_CIRCLE, ICON_CURSOR, ICON_DIAMOND, ICON_NOTE, ICON_SQUARE, ICON_SQUARE_ROUNDED, len, space};
use crate::toolbar::{self, CONTROL_HEIGHT, GROUP_HEIGHT, group, icon, pressable};
use brain_core::Form;
use gpui::{
    AnyElement, Div, InteractiveElement as _, IntoElement, ParentElement as _, Stateful, StatefulInteractiveElement as _, Styled as _,
    Context, div, prelude::FluentBuilder as _,
};

/// What a press on the canvas does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tool {
    Select,
    Note,
    Shape(Form),
    Connector,
}

pub struct Entry {
    pub tool: Tool,
    pub icon: &'static str,
    pub label: &'static str,
    /// The single key that picks it, as the tooltip and the shortcut list show it.
    pub key: &'static str,
}

/// Every tool, once. The rail, the flyout, the key bindings and the shortcut
/// list all read this table.
pub static ENTRIES: [Entry; 7] = [
    Entry { tool: Tool::Select, icon: ICON_CURSOR, label: "Select", key: "V" },
    Entry { tool: Tool::Note, icon: ICON_NOTE, label: "Note", key: "N" },
    Entry { tool: Tool::Shape(Form::Rect), icon: ICON_SQUARE, label: "Rectangle", key: "R" },
    Entry { tool: Tool::Shape(Form::Rounded), icon: ICON_SQUARE_ROUNDED, label: "Rounded rectangle", key: "U" },
    Entry { tool: Tool::Shape(Form::Ellipse), icon: ICON_CIRCLE, label: "Ellipse", key: "O" },
    Entry { tool: Tool::Shape(Form::Diamond), icon: ICON_DIAMOND, label: "Diamond", key: "D" },
    Entry { tool: Tool::Connector, icon: ICON_ARROW_UP_RIGHT, label: "Connector", key: "C" },
];

pub fn entry(tool: Tool) -> &'static Entry {
    ENTRIES.iter().find(|e| e.tool == tool).expect("ENTRIES lists every tool")
}

/// The rail's distance from the window's edge.
const MARGIN: f32 = space::S;
/// How much of the canvas's left edge the rail covers; framing content keeps clear of it.
pub const INSET: f32 = MARGIN + GROUP_HEIGHT + MARGIN;
const CARET: f32 = 8.0;

fn button(id: String, tool: Tool, on: bool, c: &Colors, cx: &mut Context<Canvas>) -> Stateful<Div> {
    let e = entry(tool);
    let ink = if on { c.on_color_1 } else { c.neutral_10 };
    pressable(id, c, cx, move |canvas, window, cx| canvas.pick_tool(tool, window, cx))
        .size(len(CONTROL_HEIGHT))
        .p(len(0.))
        .justify_center()
        .when(on, |el| el.bg(c.color_1))
        .when(!on, |el| {
            let hover = c.neutral_3;
            el.hover(move |el| el.bg(hover))
        })
        .child(icon(e.icon, ink))
        .tooltip(toolbar::tooltip(e.label, Some(e.key), c))
}

/// The rail, vertically centered on the left edge. `flyout` is the open list of forms.
pub fn render(tool: Tool, last_form: Form, flyout: bool, c: &Colors, cx: &mut Context<Canvas>) -> AnyElement {
    let shape = Tool::Shape(last_form);
    let slot = |picked: Tool, cx: &mut Context<Canvas>| button(format!("tool-{}", entry(picked).label), picked, picked == tool, c, cx);

    let caret = div()
        .id("tool-forms")
        .absolute()
        .right(len(1.))
        .bottom(len(1.))
        .size(len(CARET + 4.))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .on_mouse_down(gpui::MouseButton::Left, |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
        })
        .on_click(cx.listener(|canvas, _, _, cx| canvas.toggle_popover(Popover::Shapes, cx)))
        .child(icon(ICON_CARET_RIGHT, if matches!(tool, Tool::Shape(_)) { c.on_color_1 } else { c.neutral_7 }).size(len(CARET)));
    let flyout = flyout.then(|| {
        let forms = Form::ALL.map(|form| slot(Tool::Shape(form), cx));
        group(c)
            .flex_col()
            .absolute()
            .left(len(CONTROL_HEIGHT + space::XS))
            .top(len(0.))
            .occlude()
            .children(forms)
    });
    let shape_slot = div()
        .relative()
        .flex_none()
        .child(slot(shape, cx).debug_selector(|| "tool-shape".into()))
        .child(caret)
        .children(flyout);

    div().absolute().top_0().bottom_0().left(len(MARGIN)).flex().items_center().child(
        group(c)
            .flex_col()
            .occlude()
            .child(slot(Tool::Select, cx))
            .child(slot(Tool::Note, cx))
            .child(shape_slot)
            .child(slot(Tool::Connector, cx)),
    )
    .into_any_element()
}
