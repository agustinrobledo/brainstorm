//! Facts the canvas asks of a node's kind. Each is one exhaustive match, so a
//! new kind does not compile until it answers.

use brain_core::{Node, NodeKind, Shot};
use gpui::App;
use std::path::PathBuf;

/// The picture a node shows, for the kinds that have one.
pub fn shot(kind: &NodeKind) -> Option<&Shot> {
    match kind {
        NodeKind::Note | NodeKind::Group | NodeKind::Shape { .. } => None,
        NodeKind::Link { shot, .. } | NodeKind::Image { shot, .. } | NodeKind::File { shot, .. } => {
            Some(shot)
        }
    }
}

/// Whether any node's picture is queued for the capture worker.
pub fn awaits_capture(nodes: &[Node]) -> bool {
    nodes.iter().any(|n| matches!(shot(&n.kind), Some(Shot::Pending)))
}

#[derive(Clone, Debug, PartialEq)]
pub enum OpenTarget {
    Url(String),
    Path(PathBuf),
}

/// What a cmd-click on the node opens outside the app.
pub fn open_target(kind: &NodeKind) -> Option<OpenTarget> {
    match kind {
        NodeKind::Note | NodeKind::Group | NodeKind::Shape { .. } => None,
        NodeKind::Link { url, .. } => Some(OpenTarget::Url(url.clone())),
        NodeKind::File { path, .. } => Some(OpenTarget::Path(path.clone())),
        NodeKind::Image { shot, .. } => match shot {
            Shot::Ready { path, .. } => Some(OpenTarget::Path(path.clone())),
            Shot::Pending | Shot::Capturing | Shot::NoPicture | Shot::Failed { .. } => None,
        },
    }
}

pub fn open(target: &OpenTarget, cx: &App) {
    match target {
        OpenTarget::Url(url) => cx.open_url(url),
        OpenTarget::Path(path) => cx.open_with_system(path),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(kind: NodeKind) -> Node {
        Node {
            id: brain_core::NodeId::new(),
            board: Default::default(),
            kind,
            title: String::new(),
            body: String::new(),
            rect: brain_core::Rect { x: 0., y: 0., w: 1., h: 1. },
            created_at: 0,
            updated_at: 0,
            cover: None,
            origin: Default::default(),
            content: None,
            pdf: false,
            color: None,
        }
    }

    #[test]
    fn a_pending_picture_of_any_kind_wakes_the_capture_worker() {
        let settled = [
            node(NodeKind::Note),
            node(NodeKind::Group),
            node(NodeKind::Image { url: None, shot: ready("/shots/a.png") }),
            node(NodeKind::Link { url: "https://x.dev".into(), shot: Shot::Capturing }),
            node(NodeKind::File { path: "/a.zip".into(), shot: Shot::Failed { error: "no preview".into() } }),
        ];
        assert!(!awaits_capture(&settled));
        for pending in [
            NodeKind::Link { url: "https://x.dev".into(), shot: Shot::Pending },
            NodeKind::Image { url: Some("https://x.dev/a.png".into()), shot: Shot::Pending },
            NodeKind::File { path: "/a.pdf".into(), shot: Shot::Pending },
        ] {
            let mut nodes = settled.to_vec();
            nodes.push(node(pending.clone()));
            assert!(awaits_capture(&nodes), "{pending:?}");
        }
    }

    fn ready(path: &str) -> Shot {
        Shot::Ready { path: path.into(), aspect: 1.0 }
    }

    #[test]
    fn a_link_opens_its_url_a_file_its_path_and_an_image_its_stored_copy() {
        let link = NodeKind::Link { url: "https://x.dev".into(), shot: Shot::Pending };
        assert_eq!(open_target(&link), Some(OpenTarget::Url("https://x.dev".into())));

        let file = NodeKind::File { path: "/docs/a.pdf".into(), shot: ready("/shots/thumb.png") };
        assert_eq!(open_target(&file), Some(OpenTarget::Path("/docs/a.pdf".into())));

        let image = NodeKind::Image { url: Some("https://x.dev/a.png".into()), shot: ready("/shots/a.png") };
        assert_eq!(open_target(&image), Some(OpenTarget::Path("/shots/a.png".into())));
        let downloading = NodeKind::Image { url: Some("https://x.dev/a.png".into()), shot: Shot::Pending };
        assert_eq!(open_target(&downloading), None);
        assert_eq!(open_target(&NodeKind::Note), None);
    }
}
