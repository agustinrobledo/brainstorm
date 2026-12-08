use crate::canvas::Canvas;
use crate::card_text::{
    self, CHECKBOX, CODE_PAD, CardLayout, Line, Marker, Marks, PROGRESS, Progress, Prominence, Title,
};
use crate::editor::Editor;
use crate::interaction::{CONNECT_HANDLE_RADIUS, RESIZE_HANDLE};
use crate::style::{
    self, Colors, ICON_ARROW_UP_RIGHT, ICON_CHECK, TextStyle, Typography as _, len, radius, space,
    text, weight,
};
use brain_core::{Node, NodeId, NodeKind, Shot};
use gpui::{
    AnyElement, Bounds, Context, Div, FontStyle, HighlightStyle, InteractiveElement as _,
    IntoElement, MouseButton, ParentElement as _, Pixels, SharedString,
    StatefulInteractiveElement as _, StyledText, Styled as _, div, img, linear_color_stop, linear_gradient,
    prelude::FluentBuilder as _, px, relative, svg,
};
use gpui_component::ActiveTheme as _;
use gpui_component::input::{Input, Textarea};
use std::ops::Range;

/// Width over height of a capture (1280x800).
const SHOT_ASPECT: f32 = 1.6;

pub struct Chrome {
    pub selected: bool,
    pub connect_target: bool,
    pub prominence: Prominence,
}

/// Renders a node into `bounds` (screen pixels). Must be placed inside a
/// `Zoomed` element: everything within the card is sized in rems.
///
/// The card is the theme's Preview card surface: popup fill, radius M,
/// elevation M, and no visible edge (the theme's border widths are zero).
/// Selection keeps its own ring in the focus color.
///
/// Text comes pre-broken from `layout`, so it never rewraps while zooming.
pub fn render(
    node: &Node,
    bounds: Bounds<Pixels>,
    chrome: Chrome,
    editor: Option<&Editor>,
    layout: &CardLayout,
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

    let text = TextParts { node, editor, layout, prominence: chrome.prominence };
    let card = match &node.kind {
        NodeKind::Note | NodeKind::Image { .. } | NodeKind::File { .. } | NodeKind::Group => card.child(text_section(&text, &c, cx).flex_1()),
        NodeKind::Link { url, shot } => card.child(shot_view(shot, bounds, &c)).child(link_footer(
            &text,
            url,
            matches!(shot, Shot::Failed { .. }),
            &c,
            cx,
        )),
    };
    card.into_any_element()
}

struct TextParts<'a> {
    node: &'a Node,
    editor: Option<&'a Editor>,
    layout: &'a CardLayout,
    prominence: Prominence,
}

fn text_section(t: &TextParts, c: &Colors, cx: &mut Context<Canvas>) -> Div {
    let section = div().min_h_0().flex().flex_col();
    let Some(editor) = t.editor else {
        let (style, face) = t.prominence.title();
        return section
            .p(len(space::M))
            .gap(len(space::XS))
            .child(title_row(t, style, face, c))
            .when(t.layout.body.height > 0.0, |el| el.child(body_view(t, c, cx)));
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

/// The title, with the body's task progress on its first line.
fn title_row(t: &TextParts, style: TextStyle, face: gpui::FontWeight, c: &Colors) -> Div {
    let title = title_view(&t.layout.title, style, face, t.node, c);
    let Some(progress) = t.layout.progress else { return title };
    div()
        .flex_none()
        .flex()
        .items_start()
        .gap(len(space::XS))
        .child(title.flex_1().min_w_0())
        .child(progress_view(progress, style, c))
}

fn progress_view(progress: Progress, beside: TextStyle, c: &Colors) -> Div {
    div()
        .flex_none()
        .h(len(beside.line))
        .flex()
        .items_center()
        .whitespace_nowrap()
        .text_style(PROGRESS)
        .font_weight(weight::REGULAR)
        .text_color(c.neutral_7)
        .child(progress.label())
}

fn title_view(
    title: &Title,
    style: TextStyle,
    face: gpui::FontWeight,
    node: &Node,
    c: &Colors,
) -> Div {
    let last = title.lines.len().saturating_sub(1);
    div()
        .flex_none()
        .text_style(style)
        .font_weight(face)
        .when(node.title.trim().is_empty(), |el| el.text_color(c.neutral_7))
        .children(title.lines.iter().enumerate().map(|(i, line)| {
            visual_line(line, style, c).when(title.clamped && i == last, |el| el.truncate())
        }))
}

fn body_view(t: &TextParts, c: &Colors, cx: &mut Context<Canvas>) -> Div {
    let body = &t.layout.body;
    let mono = cx.theme().mono_font_family.clone();
    let fills = body.code_boxes.iter().map(|code| {
        div()
            .absolute()
            .left_0()
            .right_0()
            .top(len(code.top))
            .h(len(code.height))
            .rounded(len(radius::S))
            .bg(c.neutral_3)
            .when_some(code.lang.clone(), |el, lang| {
                el.child(
                    div()
                        .absolute()
                        .top(len(CODE_PAD))
                        .right(len(CODE_PAD))
                        .text_style(card_text::CODE)
                        .text_color(c.neutral_7)
                        .child(lang),
                )
            })
    });
    let lines: Vec<Div> = body
        .lines
        .iter()
        .map(|l| {
            let marker = l.line.marker.map(|m| marker_view(m, l.line.indent, &t.node.id, c, cx));
            visual_line(&l.line, l.style(), c)
                .absolute()
                .left_0()
                .right_0()
                .top(len(l.top))
                .when(l.code, |el| el.text_style(card_text::CODE).font_family(mono.clone()))
                .children(marker)
        })
        .collect();
    div()
        .relative()
        .flex_none()
        .h(len(body.height))
        .text_style(text::S)
        .text_color(c.neutral_8)
        .children(fills)
        .children(lines)
        .when_some(body.lines.last().filter(|_| body.clipped), |el, last| {
            el.child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(len(last.top))
                    .h(len(last.style().line))
                    .bg(linear_gradient(
                        180.,
                        linear_color_stop(c.popup.opacity(0.), 0.),
                        linear_color_stop(c.popup, 1.),
                    )),
            )
        })
}

/// One pre-broken line. It never wraps; the size is inherited from the zoomed
/// parent, so only the glyphs scale.
fn visual_line(line: &Line, style: TextStyle, c: &Colors) -> Div {
    div()
        .relative()
        .flex_none()
        .h(len(style.line))
        .whitespace_nowrap()
        .pl(len(line.indent))
        .child(StyledText::new(line.text.clone()).with_highlights(highlights(line, c)))
}

/// What hangs in the gutter left of a list item's first line.
fn marker_view(
    marker: Marker,
    indent: f32,
    node: &NodeId,
    c: &Colors,
    cx: &mut Context<Canvas>,
) -> AnyElement {
    let gutter = div().absolute().left(len(indent - card_text::marker_gutter(marker)));
    match marker {
        Marker::Bullet => gutter.child("•").into_any_element(),
        Marker::Number(n) => gutter.child(format!("{n}.")).into_any_element(),
        Marker::Task { index, checked } => {
            let id = node.clone();
            gutter
                .top(len((text::S.line - CHECKBOX) / 2.0))
                .child(checkbox(node, index, checked, c).on_click(cx.listener(
                    move |canvas, _, window, cx| canvas.toggle_task(&id, index, window, cx),
                )))
                .into_any_element()
        }
    }
}

/// The theme's Checkbox control, sized to a line of body text: neutral-3 box
/// (neutral-4 on hover), radius XS; checked fills with color-1 and shows the
/// mark at 70% in neutral-1.
fn checkbox(node: &NodeId, index: usize, checked: bool, c: &Colors) -> gpui::Stateful<Div> {
    let hover = c.neutral_4;
    div()
        .id((SharedString::from(node.0.clone()), index))
        .size(len(CHECKBOX))
        .flex()
        .items_center()
        .justify_center()
        .rounded(len(radius::XS))
        .cursor_pointer()
        // A press on the box must not select or drag the card.
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .map(|el| {
            if checked {
                el.bg(c.color_1).child(
                    svg().path(ICON_CHECK).size(len(CHECKBOX * 0.7)).text_color(c.neutral_1),
                )
            } else {
                el.bg(c.neutral_3).hover(move |el| el.bg(hover))
            }
        })
}

fn highlights(line: &Line, c: &Colors) -> Vec<(Range<usize>, HighlightStyle)> {
    let mut at = 0;
    let mut out = Vec::new();
    for (len, marks) in &line.runs {
        let range = at..at + len;
        at += len;
        if *marks == Marks::default() {
            continue;
        }
        let mut h = HighlightStyle::default();
        if marks.strong {
            h.font_weight = Some(weight::HEAVY);
        }
        if marks.emphasis {
            h.font_style = Some(FontStyle::Italic);
        }
        if marks.code {
            h.background_color = Some(c.neutral_3);
        }
        if marks.link {
            h.color = Some(c.color_1);
        }
        out.push((range, h));
    }
    out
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
        Shot::Ready { path, .. } => {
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
    t: &TextParts,
    url: &str,
    failed: bool,
    c: &Colors,
    cx: &mut Context<Canvas>,
) -> Div {
    let open_url = url.to_owned();
    let id = t.node.id.clone();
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
        .child(text_section(t, c, cx).when(t.editor.is_some(), |el| el.h(len(128.))))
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
