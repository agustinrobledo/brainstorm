use crate::canvas::Canvas;
use crate::editor::Editor;
use crate::interaction::{CONNECT_HANDLE_RADIUS, RESIZE_HANDLE};
use crate::palette::display_title;
use crate::style::{self, Colors, ICON_ARROW_UP_RIGHT, Typography as _, len, radius, space, text, weight};
use brain_core::{Node, NodeKind, Shot};
use gpui::{
    AnyElement, Bounds, Context, Div, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, Pixels, SharedString, StatefulInteractiveElement as _, Styled as _, div,
    img, prelude::FluentBuilder as _, px, relative, svg,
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
///
/// The card is the theme's Preview card surface: popup fill, radius M,
/// elevation M, and no visible edge (the theme's border widths are zero).
/// Selection keeps its own ring in the focus color.
pub fn render(
    node: &Node,
    bounds: Bounds<Pixels>,
    chrome: Chrome,
    editor: Option<&Editor>,
    cx: &mut Context<Canvas>,
) -> AnyElement {
    let c = style::colors(cx);
    let mut shadows = style::shadow_m(&c);
    if chrome.selected || chrome.connect_target {
        shadows.insert(0, style::ring(c.color_1));
    }
    let card = div()
        .absolute()
        .left(bounds.origin.x)
        .top(bounds.origin.y)
        .w(bounds.size.width)
        .h(bounds.size.height)
        .flex()
        .flex_col()
        .overflow_hidden()
        .rounded(len(radius::M))
        .bg(c.popup)
        .shadow(shadows)
        .text_style(text::S)
        .text_color(c.neutral_10)
        // Clicks inside the editor belong to its inputs, not to the canvas gestures.
        .when(editor.is_some(), |el| el.occlude());

    let card = match &node.kind {
        NodeKind::Note => card.child(text_section(node, editor, &c).flex_1()),
        NodeKind::Link { url, shot } => card
            .child(shot_view(shot, bounds, &c))
            .child(link_footer(node, url, matches!(shot, Shot::Failed { .. }), editor, &c, cx)),
    };
    card.into_any_element()
}

fn text_section(node: &Node, editor: Option<&Editor>, c: &Colors) -> Div {
    let section = div().min_h_0().flex().flex_col();
    let Some(editor) = editor else {
        return section
            .p(len(space::M))
            .gap(len(space::XS))
            .child(title_line(node, c))
            .when(!node.body.is_empty(), |el| {
                el.child(
                    div().flex_1().min_h_0().overflow_hidden().text_color(c.neutral_7).child(
                        // Not selectable: a drag over the text must move the node.
                        TextView::markdown(SharedString::from(node.id.0.clone()), node.body.clone())
                            .selectable(false),
                    ),
                )
            });
    };
    // The inline editor keeps its inputs chrome-less so the card does not
    // change shape when editing starts; only its typography follows the theme.
    section
        .p(len(space::XXS))
        // Text style goes on the inputs themselves: they set their own size.
        .child(
            Input::new(&editor.title)
                .appearance(false)
                .text_style(text::M)
                .font_weight(weight::MEDIUM),
        )
        .child(
            div().flex_1().min_h(len(64.)).child(
                Textarea::new(&editor.body)
                    .appearance(false)
                    .text_style(text::S)
                    .h(relative(1.)),
            ),
        )
}

fn title_line(node: &Node, c: &Colors) -> Div {
    div()
        .flex_none()
        .truncate()
        .text_style(text::M)
        .font_weight(weight::MEDIUM)
        .when(node.title.trim().is_empty(), |el| el.text_color(c.neutral_7))
        .child(display_title(node))
}

fn shot_view(shot: &Shot, bounds: Bounds<Pixels>, c: &Colors) -> Div {
    // Rounded like the card: GPUI clips children to the card's rectangle, not its corners.
    let frame = div()
        .flex_1()
        .min_h(len(48.))
        .w_full()
        .overflow_hidden()
        .rounded_t(len(radius::M))
        .bg(c.neutral_3);
    let message = |el: Div| {
        el.flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(len(space::XS))
            .p(len(space::S))
            .text_style(text::XS)
            .text_color(c.neutral_7)
    };
    match shot {
        Shot::Ready { path } => {
            // Sized to cover the whole card and anchored top-left, so the page's
            // header stays visible however the node is resized.
            let width = bounds.size.width.max(bounds.size.height * SHOT_ASPECT);
            frame.child(img(path.clone()).flex_none().w(width).h(width / SHOT_ASPECT))
        }
        Shot::Pending | Shot::Capturing => message(frame).child("Capturing page…"),
        // Retry sits in the footer's action row: a themed button does not fit
        // beside the message in a default-sized card.
        Shot::Failed { error } => message(frame).child(
            div()
                .w_full()
                .line_clamp(3)
                .text_center()
                .text_color(c.error)
                .child(format!("Capture failed: {error}")),
        ),
    }
}

fn link_footer(
    node: &Node,
    url: &str,
    failed: bool,
    editor: Option<&Editor>,
    c: &Colors,
    cx: &mut Context<Canvas>,
) -> Div {
    let open_url = url.to_owned();
    let id = node.id.clone();
    let host_row = div()
        .flex()
        .items_center()
        .gap(len(space::XS))
        .text_style(text::XS)
        .text_color(c.neutral_7)
        .child(div().flex_1().truncate().child(host_of(url).to_owned()))
        .when(failed, |el| {
            el.child(button("retry", "Retry", None, c).on_click(cx.listener(
                move |canvas, _, window, cx| canvas.retry_capture(&id, window, cx),
            )))
        })
        .child(button("open", "Open", Some(ICON_ARROW_UP_RIGHT), c).on_click(cx.listener(
            move |_, _, _, cx| cx.open_url(&open_url),
        )));
    div()
        .flex_none()
        .flex()
        .flex_col()
        .child(separator(c))
        .child(text_section(node, editor, c).when(editor.is_some(), |el| el.h(len(128.))))
        .child(host_row.px(len(space::M)).pb(len(space::M)))
}

/// The theme's horizontal Separator: an XXS-tall strip painting a 1px top edge.
fn separator(c: &Colors) -> Div {
    div().flex_none().h(len(space::XXS)).w_full().border_t_1().border_color(c.neutral_4)
}

/// The theme's secondary Button: neutral-3 fill (neutral-4-transparent on
/// hover), Body S medium label, S/L padding, radius S, XS gap. A press moves
/// it down by the theme's press distance.
fn button(
    id: &'static str,
    label: &'static str,
    icon: Option<&'static str>,
    c: &Colors,
) -> gpui::Stateful<Div> {
    let hover = style::transparent(c.neutral_4);
    div()
        .id(id)
        .relative()
        .flex_none()
        .flex()
        .items_center()
        .gap(len(space::XS))
        .px(len(space::L))
        .py(len(space::S))
        .rounded(len(radius::S))
        .bg(c.neutral_3)
        .text_style(text::S)
        .font_weight(weight::MEDIUM)
        .text_color(c.neutral_10)
        .whitespace_nowrap()
        .cursor_pointer()
        .hover(move |el| el.bg(hover))
        .active(|el| el.top(len(1.)))
        // A press on a button must not start a node drag on the canvas.
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(label)
        .when_some(icon, |el, path| {
            el.child(
                svg().path(path).flex_none().size(len(text::S.size)).text_color(c.neutral_10),
            )
        })
}

pub fn host_of(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    rest.split(['/', '?', '#']).next().unwrap_or(rest)
}

/// The connect dot on the right edge and the resize grip in the bottom-right
/// corner. Drawn in screen pixels above the nodes so they keep a constant size
/// and the dot is not clipped by the card.
pub fn handles(bounds: Bounds<Pixels>, c: &Colors) -> impl IntoElement {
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
                .border_color(c.neutral_1)
                .bg(c.color_1),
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
                .border_color(c.neutral_7),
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
