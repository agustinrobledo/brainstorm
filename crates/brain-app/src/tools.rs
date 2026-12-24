//! The tools on the left of the dock: what a press on the canvas does.

use crate::canvas::{Canvas, Popover};
use crate::style::{Colors, ICON_ARROW_UP_RIGHT, ICON_CARET_DOWN, ICON_CIRCLE, ICON_CURSOR, ICON_DIAMOND, ICON_NOTE, ICON_SQUARE, ICON_SQUARE_ROUNDED, len, space};
use crate::toolbar::{self, DOCK_CONTROL, DOCK_ICON, group, icon, pressable};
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

/// Every tool, once. The dock, the flyout, the key bindings and the shortcut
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

const CARET: f32 = 10.0;
/// The strip on the shape button's right that opens the list of forms.
const CARET_WIDTH: f32 = 16.0;

fn button(id: String, tool: Tool, on: bool, c: &Colors, cx: &mut Context<Canvas>) -> Stateful<Div> {
    let e = entry(tool);
    let ink = if on { c.on_color_1 } else { c.neutral_10 };
    pressable(id, c, cx, move |canvas, window, cx| canvas.pick_tool(tool, window, cx))
        .size(len(DOCK_CONTROL))
        .p(len(0.))
        .justify_center()
        .when(on, |el| el.bg(c.color_1))
        .when(!on, |el| {
            let hover = c.neutral_3;
            el.hover(move |el| el.bg(hover))
        })
        .child(icon(e.icon, ink).size(len(DOCK_ICON)))
        .tooltip(toolbar::tooltip(e.label, Some(e.key), c))
}

/// The tools as they sit in the dock, left to right. `flyout` is the open
/// list of forms, which rises over the shape button. Takes `on_tools` colors.
pub fn render(tool: Tool, last_form: Form, flyout: bool, c: &Colors, cx: &mut Context<Canvas>) -> Vec<AnyElement> {
    let slot = |picked: Tool, cx: &mut Context<Canvas>| button(format!("tool-{}", entry(picked).label), picked, picked == tool, c, cx);

    let hover = c.neutral_3;
    let caret = div()
        .id("tool-forms")
        .debug_selector(|| "tool-forms".into())
        .w(len(CARET_WIDTH))
        .h(len(DOCK_CONTROL))
        .flex()
        .items_center()
        .justify_center()
        .rounded(len(crate::style::RADII.s))
        .cursor_pointer()
        .when(flyout, |el| el.bg(hover))
        .hover(move |el| el.bg(hover))
        .on_mouse_down(gpui::MouseButton::Left, |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
        })
        .on_click(cx.listener(|canvas, _, _, cx| canvas.toggle_popover(Popover::Shapes, cx)))
        .when(!flyout, |el| el.tooltip(toolbar::tooltip("Shapes", None, c)))
        // Points up, where the list opens.
        .child(icon(ICON_CARET_DOWN, c.neutral_7).size(len(CARET)).with_transformation(gpui::Transformation::rotate(gpui::percentage(0.5))));
    let caret = toolbar::shares_tooltip_wait(caret, cx);
    let flyout = flyout.then(|| {
        let forms = Form::ALL.map(|form| slot(Tool::Shape(form), cx).debug_selector(move || format!("tool-{}", form.as_str())));
        toolbar::popover_enter(
            group(c).absolute().left(len(-space::XXS)).occlude().children(forms),
            "shapes-enter",
            |el, d| el.bottom(len(DOCK_CONTROL + space::XXS + space::XS - d)),
            cx,
        )
    });
    let shapes = div()
        .relative()
        .flex_none()
        .flex()
        .child(slot(Tool::Shape(last_form), cx).debug_selector(|| "tool-shape".into()))
        .child(caret)
        .children(flyout);

    vec![
        slot(Tool::Select, cx).into_any_element(),
        slot(Tool::Note, cx).into_any_element(),
        shapes.into_any_element(),
        slot(Tool::Connector, cx).into_any_element(),
    ]
}
