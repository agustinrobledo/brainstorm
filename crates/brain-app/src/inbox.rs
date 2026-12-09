//! The inbox as the app shows it: the bottom bar's list of what waits for a
//! place, whose rows are pressed or dragged onto the canvas.

use crate::activity;
use crate::boards;
use crate::canvas::Canvas;
use crate::node_view::host_of;
use crate::style::{self, Colors, ICON_FILE, ICON_IMAGE, ICON_LINK, ICON_TEXT_T, Typography as _, len, space, text};
use crate::toolbar::{icon, menu_heading};
use brain_core::{Node, NodeId, NodeKind};
use gpui::{
    AppContext as _, Context, Div, IntoElement, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div,
};
use gpui_component::ActiveTheme as _;
use std::time::{SystemTime, UNIX_EPOCH};

/// What the bottom bar shows of the inbox.
pub struct Panel<'a> {
    /// Everything waiting, newest first.
    pub items: &'a [Node],
    pub open: bool,
}

/// The item whose row is being dragged.
#[derive(Clone)]
pub struct InboxDrag(pub NodeId);

/// What follows the pointer during a drag: the item's title in a popup pill.
struct Ghost(SharedString);

impl Render for Ghost {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = style::colors(cx);
        div()
            .max_w(len(MAX_GHOST))
            .px(len(space::XS))
            .py(len(space::XXS))
            .rounded(len(c.radius.s))
            .bg(c.popup)
            .shadow(style::shadow_m(&c))
            .font_family(cx.theme().font_family.clone())
            .text_style(text::S)
            .text_color(c.neutral_10)
            .truncate()
            .child(self.0.clone())
    }
}

const MAX_GHOST: f32 = 240.;

/// What a row calls a node: its title, else where it points, else what it is.
pub fn title(node: &Node) -> String {
    let title = node.title.trim();
    if !title.is_empty() {
        return title.to_owned();
    }
    match &node.kind {
        NodeKind::Link { url, .. } => host_of(url).to_owned(),
        NodeKind::Image { url: Some(url), .. } => host_of(url).to_owned(),
        NodeKind::Image { url: None, .. } => "Image".to_owned(),
        NodeKind::File { path, .. } => path.file_name().map_or_else(|| "File".to_owned(), |n| n.to_string_lossy().into_owned()),
        NodeKind::Group => "Untitled group".to_owned(),
        NodeKind::Note => match node.body.lines().map(str::trim).find(|l| !l.is_empty()) {
            Some(line) => line.to_owned(),
            None => "Untitled note".to_owned(),
        },
    }
}

pub fn icon_of(kind: &NodeKind) -> &'static str {
    match kind {
        NodeKind::Note | NodeKind::Group => ICON_TEXT_T,
        NodeKind::Link { .. } => ICON_LINK,
        NodeKind::Image { .. } => ICON_IMAGE,
        NodeKind::File { .. } => ICON_FILE,
    }
}

/// The list inside its popover: one row per item, which lands on the open
/// board when pressed and wherever it is dropped when dragged.
pub fn list(items: &[Node], c: &Colors, cx: &mut Context<Canvas>) -> Div {
    let list = div().flex().flex_col().p(len(space::XXS)).child(menu_heading("Inbox", true, c));
    if items.is_empty() {
        return list.child(
            div().p(len(space::XS)).text_color(c.neutral_7).child("Nothing waiting. Quick capture and Claude can drop things here."),
        );
    }
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
    list.children(items.iter().enumerate().map(|(ix, node)| {
        let (id, label) = (node.id.clone(), SharedString::from(title(node)));
        let (press, drag) = (id.clone(), label.clone());
        boards::item(("inbox", ix), c, cx, move |canvas, window, cx| canvas.place_inbox_item(&press, None, window, cx))
            .on_drag(InboxDrag(id), move |_, _, _, cx| cx.new(|_| Ghost(drag.clone())))
            .child(icon(icon_of(&node.kind), c.neutral_10))
            .child(div().flex_1().min_w_0().truncate().child(label))
            // Node times are in seconds, the clock of `ago` in milliseconds.
            .child(div().flex_none().ml(len(space::S)).text_style(text::XS).text_color(c.neutral_7).child(activity::ago(node.created_at * 1000, now)))
            .into_any_element()
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use brain_core::Shot;

    fn node(kind: NodeKind, title: &str, body: &str) -> Node {
        Node {
            id: NodeId::new(),
            board: Default::default(),
            kind,
            title: title.into(),
            body: body.into(),
            rect: brain_core::Rect { x: 0., y: 0., w: 1., h: 1. },
            created_at: 0,
            updated_at: 0,
            cover: None,
            origin: Default::default(),
            content: None,
            pdf: false,
        }
    }

    #[test]
    fn an_untitled_node_is_called_by_where_it_points_or_what_it_is() {
        let link = NodeKind::Link { url: "https://docs.rs/gpui/latest".into(), shot: Shot::Pending };
        let file = NodeKind::File { path: "/docs/report.pdf".into(), shot: Shot::Pending };
        assert_eq!(title(&node(NodeKind::Note, "  Plan ", "")), "Plan");
        assert_eq!(title(&node(link, "", "")), "docs.rs");
        assert_eq!(title(&node(file, "", "")), "report.pdf");
        assert_eq!(title(&node(NodeKind::Note, "", "\n first line\nsecond")), "first line");
        assert_eq!(title(&node(NodeKind::Note, "", "")), "Untitled note");
    }
}
