use crate::canvas::Canvas;
use crate::editor::Editor;
use crate::interaction::{CONNECT_HANDLE_RADIUS, RESIZE_HANDLE};
use crate::palette::display_title;
use crate::style;
use brain_core::{Node, NodeId, NodeKind, Shot};
use gpui::{
    AnyElement, Bounds, Context, Div, FontWeight, InteractiveElement as _, IntoElement,
    MouseButton, ParentElement as _, Pixels, SharedString, StatefulInteractiveElement as _,
    Styled as _, div, img, prelude::FluentBuilder as _, px, relative, rems, rgb,
};
use gpui_component::input::{Input, Textarea};
use gpui_component::text::TextView;

/// Width over height of a capture (1280x800).
const SHOT_ASPECT: f32 = 1.6;

pub struct Chrome {
    pub selected: bool,
    pub connect_target: bool,
}

/// Renders a node into `bounds` (screen pixels). Must be placed inside a
/// `Zoomed` element: everything within the card is sized in rems.
pub fn render(
    node: &Node,
    bounds: Bounds<Pixels>,
    chrome: Chrome,
    editor: Option<&Editor>,
    cx: &mut Context<Canvas>,
) -> AnyElement {
    let border = if chrome.selected || chrome.connect_target {
        style::ACCENT
    } else {
        style::CARD_BORDER
    };
    let card = div()
        .absolute()
        .left(bounds.origin.x)
        .top(bounds.origin.y)
        .w(bounds.size.width)
        .h(bounds.size.height)
        .flex()
        .flex_col()
        .overflow_hidden()
        .rounded(rems(0.625))
        .border_1()
        .border_color(rgb(border))
        .bg(rgb(style::CARD))
        .shadow_md()
        .text_size(rems(0.875))
        .text_color(rgb(style::TEXT))
        // Clicks inside the editor belong to its inputs, not to the canvas gestures.
        .when(editor.is_some(), |el| el.occlude());

    let card = match &node.kind {
        NodeKind::Note => card.child(text_section(node, editor).flex_1()),
        NodeKind::Link { url, shot } => card
            .child(shot_view(&node.id, shot, bounds, cx))
            .child(link_footer(node, url, editor, cx)),
    };
    card.into_any_element()
}

fn text_section(node: &Node, editor: Option<&Editor>) -> Div {
    let section = div().min_h_0().flex().flex_col();
    let Some(editor) = editor else {
        return section
            .px(rems(0.875))
            .py(rems(0.75))
            .gap(rems(0.375))
            .child(title_line(node))
            .when(!node.body.is_empty(), |el| {
                el.child(
                    div().flex_1().min_h_0().overflow_hidden().text_color(rgb(style::MUTED)).child(
                        // Not selectable: a drag over the text must move the node.
                        TextView::markdown(SharedString::from(node.id.0.clone()), node.body.clone())
                            .selectable(false),
                    ),
                )
            });
    };
    section
        .p(rems(0.25))
        .child(div().font_weight(FontWeight::SEMIBOLD).child(Input::new(&editor.title).appearance(false)))
        .child(
            div()
                .flex_1()
                .min_h(rems(4.))
                .child(Textarea::new(&editor.body).appearance(false).h(relative(1.))),
        )
}

fn title_line(node: &Node) -> Div {
    div()
        .flex_none()
        .truncate()
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(rems(0.9375))
        .when(node.title.trim().is_empty(), |el| el.text_color(rgb(style::MUTED)))
        .child(display_title(node))
}

fn shot_view(id: &NodeId, shot: &Shot, bounds: Bounds<Pixels>, cx: &mut Context<Canvas>) -> Div {
    let frame = div()
        .flex_1()
        .min_h(rems(3.))
        .w_full()
        .overflow_hidden()
        .bg(rgb(style::SHOT_BACKDROP));
    let message = |el: Div| {
        el.flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(rems(0.5))
            .p(rems(0.75))
            .text_size(rems(0.8125))
            .text_color(rgb(style::MUTED))
    };
    match shot {
        Shot::Ready { path } => {
            // Sized to cover the whole card and anchored top-left, so the page's
            // header stays visible however the node is resized.
            let width = bounds.size.width.max(bounds.size.height * SHOT_ASPECT);
            frame.child(img(path.clone()).flex_none().w(width).h(width / SHOT_ASPECT))
        }
        Shot::Pending | Shot::Capturing => message(frame).child("Capturing page…"),
        Shot::Failed { error } => {
            let id = id.clone();
            message(frame)
                .child(
                    div()
                        .w_full()
                        .line_clamp(3)
                        .text_center()
                        .text_color(rgb(style::DANGER))
                        .child(format!("Capture failed: {error}")),
                )
                .child(button("retry", "Retry").on_click(cx.listener(
                    move |canvas, _, window, cx| canvas.retry_capture(&id, window, cx),
                )))
        }
    }
}

fn link_footer(node: &Node, url: &str, editor: Option<&Editor>, cx: &mut Context<Canvas>) -> Div {
    let open_url = url.to_owned();
    let host_row = div()
        .flex()
        .items_center()
        .gap(rems(0.5))
        .text_size(rems(0.75))
        .text_color(rgb(style::MUTED))
        .child(div().flex_1().truncate().child(host_of(url).to_owned()))
        .child(button("open", "Open ↗").on_click(cx.listener(move |_, _, _, cx| {
            cx.open_url(&open_url)
        })));
    div()
        .flex_none()
        .flex()
        .flex_col()
        .border_t_1()
        .border_color(rgb(style::CARD_BORDER))
        .child(text_section(node, editor).when(editor.is_some(), |el| el.h(rems(8.))))
        .child(host_row.px(rems(0.875)).pb(rems(0.625)))
}

fn button(id: &'static str, label: &'static str) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .px(rems(0.5))
        .py(rems(0.125))
        .rounded(rems(0.375))
        .border_1()
        .border_color(rgb(style::CARD_BORDER))
        .text_size(rems(0.75))
        .text_color(rgb(style::TEXT))
        .cursor_pointer()
        .hover(|el| el.bg(rgb(style::CARD_BORDER)))
        // A press on a button must not start a node drag on the canvas.
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(label)
}

pub fn host_of(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    rest.split(['/', '?', '#']).next().unwrap_or(rest)
}

/// The connect dot on the right edge and the resize grip in the bottom-right
/// corner. Drawn in screen pixels above the nodes so they keep a constant size
/// and the dot is not clipped by the card.
pub fn handles(bounds: Bounds<Pixels>) -> impl IntoElement {
    let r = px(CONNECT_HANDLE_RADIUS);
    let grip = px(RESIZE_HANDLE);
    let right = bounds.origin.x + bounds.size.width;
    let bottom = bounds.origin.y + bounds.size.height;
    div()
        .child(
            div()
                .absolute()
                .left(right - r)
                .top(bounds.origin.y + bounds.size.height / 2. - r)
                .size(r * 2.)
                .rounded_full()
                .border_2()
                .border_color(rgb(style::BACKGROUND))
                .bg(rgb(style::ACCENT)),
        )
        .child(
            div()
                .absolute()
                .left(right - grip + px(3.))
                .top(bottom - grip + px(3.))
                .size(grip - px(7.))
                .border_r_2()
                .border_b_2()
                .rounded_br(px(5.))
                .border_color(rgb(style::MUTED)),
        )
}

#[cfg(test)]
mod tests {
    use super::host_of;

    #[test]
    fn host_strips_scheme_path_and_query() {
        assert_eq!(host_of("https://docs.rs/gpui/latest?x=1"), "docs.rs");
        assert_eq!(host_of("http://example.com"), "example.com");
        assert_eq!(host_of("example.com#top"), "example.com");
    }
}
