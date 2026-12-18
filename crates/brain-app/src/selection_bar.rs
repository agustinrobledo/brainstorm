//! The small bar over a selection of notes and shapes: their color, a
//! shape's form, and delete.

use crate::canvas::Canvas;
use crate::style::{self, Colors, ICON_TRASH, Typography as _, len, space, text, weight};
use crate::tool_rail::entry;
use crate::toolbar::{self, GROUP_HEIGHT, control, group, icon, vertical_separator};
use brain_core::{Form, Hue};
use gpui::{
    AnyElement, Bounds, Context, IntoElement, InteractiveElement as _, ParentElement as _, Pixels, Point, StatefulInteractiveElement as _, Size, Styled as _, point,
    prelude::FluentBuilder as _, px,
};

/// What the bar shows for the current selection.
pub struct Bar {
    /// The selection's bounding box on screen.
    pub around: Bounds<Pixels>,
    /// `Some` when every selected node has the same setting: `Some(None)` is automatic.
    pub color: Option<Option<Hue>>,
    /// Whether any selected node is a shape; only then are the forms offered.
    pub shapes: bool,
    /// The form every selected shape shares, when they do.
    pub form: Option<Form>,
}

const ITEM: f32 = 30.0;
const DOT: f32 = 18.0;
/// Room between the bar and the selection.
const GAP: f32 = space::XS;

/// The bar's width: its buttons and separators with the gaps between them.
fn width(shapes: bool) -> f32 {
    let items = 1 + Hue::ALL.len() + if shapes { Form::ALL.len() } else { 0 } + 1;
    let separators = if shapes { 2 } else { 1 };
    let children = items + separators;
    items as f32 * ITEM + separators as f32 * space::XXS + (children - 1) as f32 * space::XXS + 2. * space::XXS
}

/// Where the bar's top-left goes: centered over the selection, clamped inside the window.
pub fn place(around: Bounds<Pixels>, shapes: bool, viewport: Size<Pixels>) -> Point<Pixels> {
    let w = width(shapes);
    let x = f32::from(around.center().x) - w / 2.;
    let y = f32::from(around.top()) - GROUP_HEIGHT - GAP;
    let room = f32::from(viewport.width) - w - space::S;
    point(px(x.min(room).max(space::S)), px(y.max(crate::top_bar::HEIGHT + space::XXS)))
}

pub fn render(bar: &Bar, viewport: Size<Pixels>, c: &Colors, cx: &mut Context<Canvas>) -> AnyElement {
    let at = place(bar.around, bar.shapes, viewport);
    let ring = |on: bool| if on { vec![style::ring(c.color_1)] } else { vec![style::ring_hairline(c)] };

    let auto = control("color-auto", c, cx, |canvas, window, cx| canvas.apply_color(None, window, cx))
        .size(len(ITEM))
        .p(len(0.))
        .justify_center()
        .tooltip(toolbar::tooltip("Automatic color", None, c))
        .debug_selector(|| "color-auto".into())
        .child(
            gpui::div()
                .size(len(DOT))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(c.neutral_4)
                .shadow(ring(bar.color == Some(None)))
                .text_style(text::XS)
                .font_weight(weight::MEDIUM)
                .text_color(c.neutral_8)
                .child("A"),
        );
    let swatches = Hue::ALL.map(|hue| {
        control(format!("color-{}", hue.as_str()), c, cx, move |canvas, window, cx| canvas.apply_color(Some(hue), window, cx))
            .size(len(ITEM))
            .p(len(0.))
            .justify_center()
            .tooltip(toolbar::tooltip(hue_label(hue), None, c))
            .debug_selector(move || format!("color-{}", hue.as_str()))
            .child(
                gpui::div()
                    .size(len(DOT))
                    .rounded_full()
                    .bg(style::chip(style::hue_degrees(hue)))
                    .shadow(ring(bar.color == Some(Some(hue)))),
            )
    });
    let forms = Form::ALL.map(|form| {
        let e = entry(crate::tool_rail::Tool::Shape(form));
        control(format!("form-{}", form.as_str()), c, cx, move |canvas, window, cx| canvas.apply_form(form, window, cx))
            .size(len(ITEM))
            .p(len(0.))
            .justify_center()
            .when(bar.form == Some(form), |el| el.bg(c.neutral_4))
            .tooltip(toolbar::tooltip(e.label, None, c))
            .debug_selector(move || format!("form-{}", form.as_str()))
            .child(icon(e.icon, c.neutral_10))
    });
    let delete = control("selection-delete", c, cx, |canvas, window, cx| canvas.delete_selection(window, cx))
        .size(len(ITEM))
        .p(len(0.))
        .justify_center()
        .tooltip(toolbar::tooltip("Delete", Some("⌫"), c))
        .debug_selector(|| "selection-delete".into())
        .child(icon(ICON_TRASH, c.neutral_10));

    group(c)
        .absolute()
        .left(at.x)
        .top(at.y)
        .items_center()
        .occlude()
        .child(auto)
        .children(swatches)
        .when(bar.shapes, |el| el.child(vertical_separator(c).my(len(space::XXS))).children(forms))
        .child(vertical_separator(c).my(len(space::XXS)))
        .child(delete)
        .into_any_element()
}

fn hue_label(hue: Hue) -> &'static str {
    match hue {
        Hue::Yellow => "Yellow",
        Hue::Blue => "Blue",
        Hue::Purple => "Purple",
        Hue::Orange => "Orange",
        Hue::Pink => "Pink",
        Hue::Green => "Green",
    }
}
