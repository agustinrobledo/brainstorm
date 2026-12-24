//! How a shape is drawn. A rectangle is a styled div; an ellipse and a diamond
//! have no div outline, so they are painted as paths and carry their own
//! selection mark along that path.

use crate::editor::Editor;
use crate::node_view::{Chrome, glow_opacity, glowing};
use crate::style::motion;
use crate::style::{self, Colors, Typography as _, len, oklch, text, weight};
use brain_core::{Form, Node};
use gpui::{
    AnyElement, Bounds, Div, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, PathBuilder, Pixels,
    Styled as _, Window, AnimationExt as _, canvas, div, point, prelude::FluentBuilder as _, px, relative,
};
use gpui_component::input::Input;

/// A rectangle's corner, in world units.
const RECT_RADIUS: f32 = 8.0;
/// The share of a shape's width its text may fill, so it stays inside the outline.
fn text_room(form: Form) -> f32 {
    match form {
        Form::Rect | Form::Rounded => 0.9,
        Form::Ellipse => 0.74,
        Form::Diamond => 0.56,
    }
}

/// Four cubic beziers come closest to a circle with handles this far along the radius.
const KAPPA: f32 = 0.5523;
const OUTLINE_WIDTH: f32 = 1.5;
const HALO_RINGS: u32 = 10;
const HALO_STEP: f32 = 1.2;
/// A ring is a thin stroke, so the glow's strength is scaled up to read as the card glow does.
const HALO_ALPHA: f32 = 0.28;
const LIFT_STEPS: u32 = 4;
const LIFT_STEP: f32 = 1.5;
const SELECTION_REACH: f32 = 4.0;
const SELECTION_WIDTH: f32 = 2.5;

fn outlined(form: Form) -> bool {
    matches!(form, Form::Ellipse | Form::Diamond)
}

/// Traces the closed outline of an ellipse or a diamond filling `b`.
fn trace(path: &mut PathBuilder, form: Form, b: Bounds<Pixels>) {
    let (x, y) = (f32::from(b.origin.x), f32::from(b.origin.y));
    let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    let at = |x: f32, y: f32| point(px(x), px(y));
    if form == Form::Diamond {
        path.move_to(at(cx, y));
        path.line_to(at(x + w, cy));
        path.line_to(at(cx, y + h));
        path.line_to(at(x, cy));
        path.close();
        return;
    }
    let (rx, ry) = (w / 2.0, h / 2.0);
    path.move_to(at(cx + rx, cy));
    path.cubic_bezier_to(at(cx, cy + ry), at(cx + rx, cy + KAPPA * ry), at(cx + KAPPA * rx, cy + ry));
    path.cubic_bezier_to(at(cx - rx, cy), at(cx - KAPPA * rx, cy + ry), at(cx - rx, cy + KAPPA * ry));
    path.cubic_bezier_to(at(cx, cy - ry), at(cx - rx, cy - KAPPA * ry), at(cx - KAPPA * rx, cy - ry));
    path.cubic_bezier_to(at(cx + rx, cy), at(cx + KAPPA * rx, cy - ry), at(cx + rx, cy - KAPPA * ry));
    path.close();
}

fn grown(b: Bounds<Pixels>, by: f32) -> Bounds<Pixels> {
    Bounds::new(b.origin - point(px(by), px(by)), b.size + gpui::size(px(by * 2.0), px(by * 2.0)))
}

fn fill(window: &mut Window, form: Form, b: Bounds<Pixels>, color: Hsla) {
    let mut path = PathBuilder::fill();
    trace(&mut path, form, b);
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

fn stroke(window: &mut Window, form: Form, b: Bounds<Pixels>, color: Hsla, width: f32) {
    let mut path = PathBuilder::stroke(px(width));
    trace(&mut path, form, b);
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

/// The edge that sets a pale shape off the canvas: its own hue, darker.
fn edge(hue: f32, c: &Colors) -> Hsla {
    if c.dark { oklch(0.55, 0.07, hue) } else { oklch(0.8, 0.08, hue) }
}

/// An ellipse or diamond as a painted path: a soft drop, the fill, a hairline
/// edge, and the selection mark along the outline.
fn painted(form: Form, fill_color: Hsla, hue: f32, lit: bool, dimmed: bool, glow: f32, c: Colors) -> gpui::Canvas<()> {
    canvas(
        |_, _, _| {},
        move |b, _, window, _| {
            // The Claude glow as rings of the outline, widening and fading.
            for ring in 1..=HALO_RINGS {
                let share = 1.0 - (ring - 1) as f32 / HALO_RINGS as f32;
                stroke(window, form, grown(b, ring as f32 * HALO_STEP), c.color_1.opacity(glow * share * HALO_ALPHA), HALO_STEP * 1.5);
            }
            // A path has no blur, so the drop is a few faint steps of it. None
            // under a see-through shape, where it would show as a smudge.
            if !dimmed {
                for step in 1..=LIFT_STEPS {
                    let lift = Bounds::new(b.origin + point(px(0.), px(step as f32 * LIFT_STEP)), b.size);
                    fill(window, form, lift, c.shadow.opacity(if c.dark { 0.1 } else { 0.03 }));
                }
            }
            fill(window, form, b, fill_color);
            stroke(window, form, b, edge(hue, &c), OUTLINE_WIDTH);
            if lit {
                stroke(window, form, grown(b, SELECTION_REACH), c.color_1, SELECTION_WIDTH);
            }
        },
    )
    .absolute()
    .size_full()
}

/// A shape drawn into `bounds` (screen pixels), inside the zoomed layer like
/// every card. The title sits centered; while it is edited its input takes
/// the same place.
pub fn render(node: &Node, form: Form, bounds: Bounds<Pixels>, chrome: &Chrome, editor: Option<&Editor>, c: &Colors) -> AnyElement {
    let lit = chrome.selected || chrome.connect_target;
    let dimmed = chrome.dimmed;
    let hue = style::hue_of(node);
    let fill_color = style::sticky(node, c);
    let detail = if editor.is_some() { 1.0 } else { chrome.detail };
    let room = text_room(form);

    let label = div().w(relative(room)).max_h(relative(1.0)).overflow_hidden().text_center();
    let label = match editor {
        Some(editor) => label.child(Input::new(&editor.title).appearance(false).text_style(text::S).font_weight(weight::MEDIUM).text_center()),
        None => label
            .text_style(text::S)
            .font_weight(weight::MEDIUM)
            .text_color(c.neutral_10)
            .when(chrome.hide_title, |el| el.opacity(0.))
            .child(node.title.clone()),
    };
    let text = div()
        .absolute()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .when(detail < 1.0, |el| el.opacity(detail))
        .when(detail > 0.0, |el| el.child(label));

    let placed = div()
        .absolute()
        .left(bounds.origin.x)
        .top(bounds.origin.y)
        .w(bounds.size.width)
        .h(bounds.size.height)
        .text_color(c.neutral_10)
        .when(chrome.dimmed, |el| el.opacity(style::DIM_OPACITY))
        // Clicks inside the editor belong to its input, not to the canvas gestures.
        .when(editor.is_some(), |el| el.occlude());

    if outlined(form) {
        let c = *c;
        let shape = if chrome.reading {
            painted(form, fill_color, hue, lit, dimmed, 0.0, c)
                .with_animation("reading", motion::pulse(), move |_, t| painted(form, fill_color, hue, lit, dimmed, glow_opacity(true, 0.0, t), c))
                .into_any_element()
        } else {
            painted(form, fill_color, hue, lit, dimmed, glow_opacity(false, chrome.fresh.glow(), 0.0), c).into_any_element()
        };
        return placed.child(shape).child(text).into_any_element();
    }
    let radius = if form == Form::Rounded { style::RADII.card } else { RECT_RADIUS };
    let mut shadows = if chrome.dimmed { vec![style::ring_hairline(c)] } else { style::shadow_card(c) };
    if lit {
        shadows.extend(style::selection_rings(c));
    }
    let card: Div = placed.rounded(len(radius)).overflow_hidden().bg(fill_color).shadow(shadows.clone()).child(text);
    glowing(card, chrome, shadows, c)
}

/// What a note or shape about to be placed will look like, while the pointer
/// drags out its rect: a dashed accent outline, or a thin solid one along an
/// ellipse's or a diamond's path.
pub fn ghost(form: Option<Form>, bounds: Bounds<Pixels>, c: &Colors) -> AnyElement {
    let color = c.color_1;
    let at = div().absolute().left(bounds.origin.x).top(bounds.origin.y).w(bounds.size.width).h(bounds.size.height);
    match form {
        Some(form) if outlined(form) => at
            .child(
                canvas(|_, _, _| {}, move |b, _, window, _| stroke(window, form, b, color, 1.5)).absolute().size_full(),
            )
            .into_any_element(),
        Some(Form::Rounded) => at.rounded(len(style::RADII.card)).border_1().border_dashed().border_color(color).into_any_element(),
        Some(_) => at.rounded(len(RECT_RADIUS)).border_1().border_dashed().border_color(color).into_any_element(),
        None => at.rounded(len(style::RADII.card)).border_1().border_dashed().border_color(color).into_any_element(),
    }
}
