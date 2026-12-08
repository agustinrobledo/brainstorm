use crate::canvas::Canvas;
use crate::style::{self, Typography as _, len, radius, space, text};
use brain_core::{Graph, Node, NodeKind};
use gpui::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div,
    prelude::FluentBuilder as _, px,
};
use gpui_component::input::{Input, InputEvent, InputState};

const MAX_MATCHES: usize = 8;

/// The quick-jump palette: a query and the highlighted row. Matches are
/// derived from the graph on every render, so they can never go stale.
pub struct Palette {
    pub input: Entity<InputState>,
    pub highlighted: usize,
    _subscription: Subscription,
}

impl Palette {
    pub fn new(window: &mut Window, cx: &mut Context<Canvas>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Jump to a note or link…"));
        let _subscription =
            cx.subscribe_in(&input, window, |canvas, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => canvas.palette_query_changed(cx),
                InputEvent::PressEnter { .. } => canvas.palette_confirm(window, cx),
                _ => {}
            });
        input.update(cx, |s, cx| s.focus(window, cx));
        Self { input, highlighted: 0, _subscription }
    }

    pub fn matches<'a>(&self, graph: &'a Graph, cx: &Context<Canvas>) -> Vec<&'a Node> {
        matches(graph, &self.input.read(cx).value())
    }
}

/// Case-insensitive substring match; title hits rank above body and url hits.
pub fn matches<'a>(graph: &'a Graph, query: &str) -> Vec<&'a Node> {
    let query = query.trim().to_lowercase();
    let has = |s: &str| s.to_lowercase().contains(&query);
    let (mut by_title, mut by_rest) = (vec![], vec![]);
    for node in &graph.nodes {
        if has(&node.title) {
            by_title.push(node);
        } else if has(&node.body) || source(node).is_some_and(|s| has(&s)) {
            by_rest.push(node);
        }
    }
    by_title.extend(by_rest);
    by_title.truncate(MAX_MATCHES);
    by_title
}

/// A modal Autocomplete: the theme's Dialog backdrop under an Autocomplete
/// popover that holds the input part, the option rows, and the empty message.
pub fn render(palette: &Palette, graph: &Graph, cx: &mut Context<Canvas>) -> impl IntoElement {
    let c = style::colors(cx);
    let rows = palette.matches(graph, cx);
    let highlighted = palette.highlighted.min(rows.len().saturating_sub(1));
    let nothing = rows.is_empty();

    div()
        .absolute()
        .inset_0()
        .occlude()
        .flex()
        .items_start()
        .justify_center()
        .pt(px(110.))
        .bg(c.backdrop)
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|canvas, _, window, cx| canvas.close_palette(window, cx)),
        )
        .child(
            div()
                .w(px(520.))
                .flex()
                .flex_col()
                .gap(len(space::XXS))
                .p(len(space::XXS))
                .overflow_hidden()
                .rounded(len(radius::S))
                .bg(c.popup)
                .shadow(style::shadow_m(&c))
                .text_style(text::S)
                .text_color(c.neutral_10)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .p(len(space::S))
                        .rounded(len(radius::S))
                        .bg(c.neutral_3)
                        .child(Input::new(&palette.input).appearance(false).text_style(text::S)),
                )
                .when(nothing, |el| {
                    el.child(
                        div()
                            .px(len(space::XS))
                            .py(len(space::S))
                            .text_color(c.neutral_7)
                            .child("No matches"),
                    )
                })
                .children(rows.into_iter().enumerate().map(|(ix, node)| {
                    let id = node.id.clone();
                    let fill = c.neutral_3;
                    div()
                        .id(("palette-row", ix))
                        .p(len(space::XS))
                        .rounded(len(radius::S))
                        .flex()
                        .flex_col()
                        .cursor_pointer()
                        .when(ix == highlighted, |el| el.bg(fill))
                        .hover(move |el| el.bg(fill))
                        .on_click(cx.listener(move |canvas, _, window, cx| {
                            canvas.jump_to(&id, window, cx)
                        }))
                        .child(div().truncate().child(display_title(node)))
                        .child(
                            div()
                                .text_style(text::XS)
                                .truncate()
                                .text_color(c.neutral_7)
                                .child(subtitle(node)),
                        )
                })),
        )
}

pub fn display_title(node: &Node) -> String {
    if node.title.trim().is_empty() { "Untitled".into() } else { node.title.clone() }
}

/// Where a node's content comes from, for the kinds that point somewhere.
fn source(node: &Node) -> Option<String> {
    match &node.kind {
        NodeKind::Note | NodeKind::Group => None,
        NodeKind::Link { url, .. } => Some(url.clone()),
        NodeKind::Image { url, .. } => url.clone(),
        NodeKind::File { path, .. } => Some(path.to_string_lossy().into_owned()),
    }
}

fn subtitle(node: &Node) -> String {
    source(node)
        .unwrap_or_else(|| node.body.lines().find(|l| !l.trim().is_empty()).unwrap_or("").into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use brain_core::{NodeId, Rect, Shot};

    fn node(title: &str, body: &str, kind: NodeKind) -> Node {
        Node {
            id: NodeId(title.into()),
            kind,
            title: title.into(),
            body: body.into(),
            rect: Rect { x: 0., y: 0., w: 1., h: 1. },
            created_at: 0,
            updated_at: 0,
        }
    }

    #[test]
    fn title_hits_rank_first_then_body_and_url() {
        let link = NodeKind::Link { url: "https://docs.rs/gpui".into(), shot: Shot::Pending };
        let graph = Graph {
            nodes: vec![
                node("Cooking", "nothing about rust", NodeKind::Note),
                node("Docs", "", link),
                node("Rust notes", "", NodeKind::Note),
                node("Unrelated", "", NodeKind::Note),
            ],
            edges: vec![],
        };
        let titles = |q| matches(&graph, q).iter().map(|n| n.title.as_str()).collect::<Vec<_>>();
        assert_eq!(titles("RUST"), ["Rust notes", "Cooking"]);
        assert_eq!(titles("gpui"), ["Docs"]);
        assert_eq!(titles(""), ["Cooking", "Docs", "Rust notes", "Unrelated"]);
        assert_eq!(titles("zzz"), Vec::<&str>::new());
    }
}
