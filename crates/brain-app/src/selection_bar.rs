//! The small bar over a selection of notes and shapes: their color, a
//! shape's form, and delete.

use crate::canvas::Canvas;
use crate::style::{self, Colors, ICON_TRASH, Typography as _, len, space, text, weight};
use crate::tools::entry;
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
/// The ring around the color in use: 2px of line, 2px off the dot.
const RING: f32 = DOT + 8.;
/// Room between the bar and the selection.
const GAP: f32 = space::XS;

/// The bar's width: its buttons and separators with the gaps between them.
fn width(shapes: bool) -> f32 {
    let items = 1 + Hue::ALL.len() + if shapes { Form::ALL.len() } else { 0 } + 1;
    let separators = if shapes { 2 } else { 1 };
    let children = items + separators;
    items as f32 * ITEM + separators as f32 * space::XXS + (children - 1) as f32 * space::XXS + 2. * space::XXS
}

/// Where the bar's top-left goes: centered over the selection, or under it
/// when the top bar leaves no room above. It stays with the selection: kept
/// inside the window only while the selection still shows there, so it leaves
/// the window with it instead of following the user around the canvas.
pub fn place(around: Bounds<Pixels>, shapes: bool, viewport: Size<Pixels>) -> Point<Pixels> {
    let w = width(shapes);
    let (left, right) = (f32::from(around.left()), f32::from(around.right()));
    let (top, bottom) = (f32::from(around.top()), f32::from(around.bottom()));
    let (min_y, max_y) = (crate::top_bar::HEIGHT + space::XXS, f32::from(viewport.height) - crate::bottom_bar::HEIGHT - GROUP_HEIGHT);

    let x = (left + right) / 2. - w / 2.;
    let room = f32::from(viewport.width) - w - space::S;
    // Inside the window, but its middle never past the selection's own edges.
    let x = x.min(room).max(space::S).min(right - w / 2.).max(left - w / 2.);

    let above = top - GROUP_HEIGHT - GAP;
    let below = bottom + GAP;
    let y = if above >= min_y {
        above
    } else if below <= max_y {
        below
    } else {
        // Taller than the window: held at the top while the selection reaches
        // there, then gone with its bottom edge.
        min_y.min(bottom - GROUP_HEIGHT)
    };
    point(px(x), px(y))
}

pub fn render(bar: &Bar, viewport: Size<Pixels>, c: &Colors, cx: &mut Context<Canvas>) -> AnyElement {
    let at = place(bar.around, bar.shapes, viewport);
    let c = &style::on_tools(c);
    // Light, with a gap: the accent is lost around a swatch of its own hue. A
    // border, since a shadow's spread does not round with its circle.
    let ringed = |on: bool, dot: gpui::Div| {
        gpui::div()
            .flex_none()
            .size(len(RING))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .border_2()
            .border_color(if on { c.neutral_10 } else { gpui::transparent_black() })
            .child(dot)
    };

    let auto = control("color-auto", c, cx, |canvas, window, cx| canvas.apply_color(None, window, cx))
        .size(len(ITEM))
        .p(len(0.))
        .justify_center()
        .tooltip(toolbar::tooltip("Automatic color", None, c))
        .debug_selector(|| "color-auto".into())
        .child(ringed(
            bar.color == Some(None),
            gpui::div()
                .size(len(DOT))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(c.neutral_4)
                .shadow(vec![style::ring_hairline(c)])
                .text_style(text::XS)
                .font_weight(weight::MEDIUM)
                .text_color(c.neutral_8)
                .child("A"),
        ));
    let swatches = Hue::ALL.map(|hue| {
        control(format!("color-{}", hue.as_str()), c, cx, move |canvas, window, cx| canvas.apply_color(Some(hue), window, cx))
            .size(len(ITEM))
            .p(len(0.))
            .justify_center()
            .tooltip(toolbar::tooltip(hue_label(hue), None, c))
            .debug_selector(move || format!("color-{}", hue.as_str()))
            .child(ringed(
                bar.color == Some(Some(hue)),
                gpui::div()
                    .size(len(DOT))
                    .rounded_full()
                    .bg(style::chip(style::hue_degrees(hue)))
                    .shadow(vec![style::ring_hairline(c)]),
            ))
    });
    let forms = Form::ALL.map(|form| {
        let e = entry(crate::tools::Tool::Shape(form));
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

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::size;

    const WINDOW: Size<Pixels> = Size { width: px(1200.), height: px(800.) };

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
    }

    #[test]
    fn the_bar_sits_over_the_selection_when_there_is_room() {
        let at = place(rect(400., 300., 200., 100.), false, WINDOW);
        assert_eq!(at.y, px(300. - GROUP_HEIGHT - GAP));
    }

    #[test]
    fn near_the_top_bar_it_goes_under_the_selection() {
        let at = place(rect(400., 60., 200., 100.), false, WINDOW);
        assert_eq!(at.y, px(160. + GAP));
    }

    #[test]
    fn it_leaves_the_window_with_the_selection_instead_of_following() {
        let gone_up = place(rect(400., -500., 200., 100.), false, WINDOW);
        assert!(gone_up.y + px(GROUP_HEIGHT) < px(0.), "{gone_up:?}");
        let gone_down = place(rect(400., 1500., 200., 100.), false, WINDOW);
        assert!(gone_down.y > px(1400.), "{gone_down:?}");
        let gone_left = place(rect(-900., 300., 200., 100.), false, WINDOW);
        assert!(gone_left.x + px(width(false)) < px(0.), "{gone_left:?}");
    }

    #[test]
    fn over_a_selection_taller_than_the_window_it_holds_at_the_top_while_it_shows() {
        let tall = place(rect(400., -300., 200., 2000.), false, WINDOW);
        assert_eq!(tall.y, px(crate::top_bar::HEIGHT + space::XXS));
    }
}
