use crate::canvas::Canvas;
use crate::toolbar::{self, CONTROL_HEIGHT};
use crate::top_bar;
use crate::style::{self, ICON_MAGNIFYING_GLASS, Typography as _, len, space, text, weight};
use brain_core::{Board, Graph, Hit, MATCH_END, MATCH_START, Node, NodeKind, Store};
use gpui::{
    AppContext as _, Context, Entity, HighlightStyle, InteractiveElement as _, IntoElement,
    MouseButton, ParentElement as _, StatefulInteractiveElement as _, Styled as _, StyledText,
    Subscription, Window, div, prelude::FluentBuilder as _, px,
};
use gpui_component::input::{Input, InputEvent, InputState};
use std::ops::Range;

const MAX_MATCHES: usize = 8;

pub struct Palette {
    pub input: Entity<InputState>,
    pub highlighted: usize,
    pub rows: Vec<Row>,
    _subscription: Subscription,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub node: Node,
    pub snippet: String,
    pub elsewhere: Option<String>,
}

impl Palette {
    pub fn new(window: &mut Window, cx: &mut Context<Canvas>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Search every board…"));
        let _subscription =
            cx.subscribe_in(&input, window, |canvas, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => canvas.palette_query_changed(cx),
                InputEvent::PressEnter { .. } => canvas.palette_confirm(window, cx),
                _ => {}
            });
        input.update(cx, |s, cx| s.focus(window, cx));
        Self { input, highlighted: 0, rows: Vec::new(), _subscription }
    }

    pub fn refresh(&mut self, store: &Store, graph: &Graph, boards: &[Board], cx: &Context<Canvas>) {
        let query = self.input.read(cx).value().to_string();
        self.rows = rows(store, graph, boards, &query);
    }
}

pub fn rows(store: &Store, graph: &Graph, boards: &[Board], query: &str) -> Vec<Row> {
    if query.trim().is_empty() {
        return graph
            .nodes
            .iter()
            .take(MAX_MATCHES)
            .map(|node| Row { node: node.clone(), snippet: String::new(), elsewhere: None })
            .collect();
    }
    let hits = store.search(query, MAX_MATCHES).unwrap_or_else(|e| {
        eprintln!("brain: searching: {e:#}");
        Vec::new()
    });
    hits.into_iter()
        .map(|Hit { node, snippet }| {
            let elsewhere = (&node.board != store.board()).then(|| {
                if node.board.is_inbox() {
                    "Inbox".to_owned()
                } else {
                    boards.iter().find(|b| b.id == node.board).map(|b| b.name.clone()).unwrap_or_default()
                }
            });
            Row { node, snippet, elsewhere }
        })
        .collect()
}

pub fn marked(snippet: &str) -> (String, Vec<Range<usize>>) {
    let (mut text, mut ranges, mut start) = (String::new(), Vec::new(), None);
    for ch in snippet.chars() {
        match ch {
            MATCH_START => start = Some(text.len()),
            MATCH_END => ranges.extend(start.take().map(|s| s..text.len())),
            ch => text.push(ch),
        }
    }
    (text.replace('\n', " "), ranges)
}

/// A modal Autocomplete: the theme's Dialog backdrop under an Autocomplete
/// popover that holds the input part, the option rows, and the empty message.
/// It opens in place of the title bar's search field: the input lands on the
/// field's center line and keeps its icon and height, so the field you
/// pressed is the one you type in, widened, with the matches dropping below.
pub fn render(palette: &Palette, cx: &mut Context<Canvas>) -> impl IntoElement {
    let c = style::colors(cx);
    let rows = &palette.rows;
    let highlighted = palette.highlighted.min(rows.len().saturating_sub(1));
    let nothing = rows.is_empty();

    div()
        .absolute()
        .inset_0()
        .occlude()
        .flex()
        .items_start()
        .justify_center()
        // The popover's XXS padding above the input, taken from the field's top.
        .pt(len((top_bar::HEIGHT - CONTROL_HEIGHT) / 2. - space::XXS))
        .bg(c.backdrop)
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|canvas, _, window, cx| canvas.close_palette(window, cx)),
        )
        .child(
            div()
                .w(px(toolbar::FIELD_WIDTH))
                .flex()
                .flex_col()
                .gap(len(space::XXS))
                .p(len(space::XXS))
                .overflow_hidden()
                .rounded(len(c.radius.s))
                .bg(c.popup)
                .shadow(style::shadow_m(&c))
                .text_style(text::S)
                .text_color(c.neutral_10)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(len(space::XS))
                        .px(len(space::XS))
                        .h(len(CONTROL_HEIGHT))
                        .rounded(len(c.radius.s))
                        .bg(c.neutral_3)
                        .child(toolbar::icon(ICON_MAGNIFYING_GLASS, c.neutral_7))
                        .child(
                            div().flex_1().min_w_0().child(
                                Input::new(&palette.input)
                                    .appearance(false)
                                    .text_style(text::S)
                                    .p_0()
                                    .h(len(text::S.line)),
                            ),
                        ),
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
                .children(rows.iter().enumerate().map(|(ix, row)| {
                    let id = row.node.id.clone();
                    let fill = c.neutral_3;
                    let (detail, matches) = if row.snippet.is_empty() {
                        (subtitle(&row.node), Vec::new())
                    } else {
                        marked(&row.snippet)
                    };
                    let strong = HighlightStyle { color: Some(c.neutral_10), font_weight: Some(weight::MEDIUM), ..Default::default() };
                    let detail = StyledText::new(detail).with_highlights(matches.into_iter().map(|r| (r, strong)));
                    div()
                        .id(("palette-row", ix))
                        .p(len(space::XS))
                        .rounded(len(c.radius.s))
                        .flex()
                        .flex_col()
                        .cursor_pointer()
                        .when(ix == highlighted, |el| el.bg(fill))
                        .hover(move |el| el.bg(fill))
                        .on_click(cx.listener(move |canvas, _, window, cx| {
                            canvas.jump_to(&id, window, cx)
                        }))
                        .child(
                            div()
                                .flex()
                                .gap(len(space::S))
                                .child(div().flex_1().min_w_0().truncate().child(display_title(&row.node)))
                                .children(row.elsewhere.as_ref().map(|board| {
                                    div().flex_none().max_w(px(160.)).truncate().text_style(text::XS).text_color(c.neutral_6).child(board.clone())
                                })),
                        )
                        .child(
                            div()
                                .text_style(text::XS)
                                .truncate()
                                .text_color(c.neutral_7)
                                .child(detail),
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

    #[test]
    fn a_snippet_loses_its_markers_and_keeps_where_they_were() {
        assert_eq!(marked("a \u{2}café\u{3} and\n\u{2}tea\u{3}…"), ("a café and tea…".to_owned(), vec![2..7, 12..15]));
        assert_eq!(marked("plain"), ("plain".to_owned(), vec![]));
    }

    #[test]
    fn no_query_lists_the_board_and_a_query_searches_every_board_naming_the_other_ones() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(dir.path()).unwrap();
        let home = store.board().clone();
        store.create_note("Rust notes", "", None).unwrap();
        let trips = store.create_board("Trips").unwrap();
        store.use_board(&trips.id).unwrap();
        store.create_note("Rust belt road trip", "", None).unwrap();
        store.use_board(&home).unwrap();
        let (graph, boards) = (store.graph().unwrap(), store.boards().unwrap());

        let empty = rows(&store, &graph, &boards, " ");
        assert_eq!(empty.iter().map(|r| r.node.title.as_str()).collect::<Vec<_>>(), ["Rust notes"]);
        let found = rows(&store, &graph, &boards, "rust");
        let shown: Vec<_> = found.iter().map(|r| (r.node.title.as_str(), r.elsewhere.as_deref())).collect();
        assert_eq!(shown, [("Rust notes", None), ("Rust belt road trip", Some("Trips"))]);

        store.use_board(&brain_core::BoardId::inbox()).unwrap();
        store.create_note("Rust reading list", "", None).unwrap();
        store.use_board(&home).unwrap();
        let found = rows(&store, &graph, &boards, "reading");
        assert_eq!(found.iter().map(|r| r.elsewhere.as_deref()).collect::<Vec<_>>(), [Some("Inbox")]);
    }
}
