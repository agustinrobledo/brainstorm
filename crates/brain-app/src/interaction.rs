use crate::camera::World;
use brain_core::{Node, NodeId, Rect};
use gpui::{Pixels, Point};
use std::collections::BTreeSet;

/// What the pointer is doing between mouse down and mouse up. Exactly one
/// gesture is live at a time; the mouse handlers dispatch on this.
pub enum Interaction {
    Idle,
    Panning {
        last: Point<Pixels>,
    },
    DraggingNodes {
        start: World,
        origins: Vec<(NodeId, Rect)>,
        /// A press that never moves collapses the selection to this node on release.
        pressed: NodeId,
        moved: bool,
    },
    Marquee {
        start: World,
        current: World,
        /// Selection to extend (shift held); empty otherwise.
        base: BTreeSet<NodeId>,
    },
    Connecting {
        from: NodeId,
        cursor: World,
    },
    Resizing {
        id: NodeId,
        start: World,
        origin: Rect,
    },
}

impl Interaction {
    /// Nodes whose rect the user is changing right now; a reload must not move them.
    pub fn held_nodes(&self) -> Vec<&NodeId> {
        match self {
            Self::DraggingNodes { origins, .. } => origins.iter().map(|(id, _)| id).collect(),
            Self::Resizing { id, .. } => vec![id],
            _ => vec![],
        }
    }
}

pub const MIN_NODE_SIZE: (f32, f32) = (160.0, 80.0);
/// Screen-pixel sizes of the handles; divide by zoom to get world units.
pub const RESIZE_HANDLE: f32 = 16.0;
pub const CONNECT_HANDLE_RADIUS: f32 = 6.0;
const CONNECT_HIT_RADIUS: f32 = 11.0;

#[derive(Clone, Debug, PartialEq)]
pub enum Hit {
    Empty,
    Node(NodeId),
    ResizeHandle(NodeId),
    ConnectHandle(NodeId),
}

pub fn contains(r: Rect, p: World) -> bool {
    p.x >= r.x && p.x <= r.x + r.w && p.y >= r.y && p.y <= r.y + r.h
}

pub fn intersects(a: Rect, b: Rect) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

pub fn rect_between(a: World, b: World) -> Rect {
    Rect { x: a.x.min(b.x), y: a.y.min(b.y), w: (a.x - b.x).abs(), h: (a.y - b.y).abs() }
}

pub fn connect_handle_center(r: Rect) -> World {
    World { x: r.x + r.w, y: r.y + r.h / 2.0 }
}

/// `nodes` is in paint order (last is topmost). Handles exist only on nodes for
/// which `has_handles` is true, and win over any node body because they are
/// painted above the nodes.
pub fn hit_test(
    nodes: &[Node],
    p: World,
    zoom: f32,
    has_handles: impl Fn(&NodeId) -> bool,
) -> Hit {
    for node in nodes.iter().rev().filter(|n| has_handles(&n.id)) {
        let r = node.rect;
        let c = connect_handle_center(r);
        let reach = CONNECT_HIT_RADIUS / zoom;
        if (p.x - c.x).abs() <= reach && (p.y - c.y).abs() <= reach {
            return Hit::ConnectHandle(node.id.clone());
        }
        let grip = RESIZE_HANDLE / zoom;
        let corner = Rect { x: r.x + r.w - grip, y: r.y + r.h - grip, w: grip, h: grip };
        if contains(corner, p) {
            return Hit::ResizeHandle(node.id.clone());
        }
    }
    nodes
        .iter()
        .rev()
        .find(|n| contains(n.rect, p))
        .map_or(Hit::Empty, |n| Hit::Node(n.id.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use brain_core::NodeKind;

    fn node(id: &str, x: f32, y: f32) -> Node {
        Node {
            id: NodeId(id.into()),
            kind: NodeKind::Note,
            title: String::new(),
            body: String::new(),
            rect: Rect { x, y, w: 200., h: 100. },
            created_at: 0,
            updated_at: 0,
        }
    }

    fn id(s: &str) -> NodeId {
        NodeId(s.into())
    }

    #[test]
    fn topmost_node_wins_and_empty_space_is_empty() {
        let nodes = [node("a", 0., 0.), node("b", 100., 50.)];
        let hit = |x, y| hit_test(&nodes, World { x, y }, 1.0, |_| false);
        assert_eq!(hit(150., 75.), Hit::Node(id("b")));
        assert_eq!(hit(50., 25.), Hit::Node(id("a")));
        assert_eq!(hit(500., 500.), Hit::Empty);
    }

    #[test]
    fn handles_only_exist_on_nodes_that_show_them() {
        let nodes = [node("a", 0., 0.)];
        let at = |x, y, shown: bool| hit_test(&nodes, World { x, y }, 1.0, move |_| shown);
        assert_eq!(at(195., 95., true), Hit::ResizeHandle(id("a")));
        assert_eq!(at(195., 95., false), Hit::Node(id("a")));
        assert_eq!(at(205., 50., true), Hit::ConnectHandle(id("a")));
        assert_eq!(at(205., 50., false), Hit::Empty);
    }

    #[test]
    fn handle_reach_is_constant_on_screen() {
        let nodes = [node("a", 0., 0.)];
        let at = |x, zoom| hit_test(&nodes, World { x, y: 50. }, zoom, |_| true);
        assert_eq!(at(215., 0.5), Hit::ConnectHandle(id("a")));
        assert_eq!(at(215., 1.0), Hit::Empty);
    }

    #[test]
    fn marquee_rect_is_normalized() {
        let r = rect_between(World { x: 10., y: 40. }, World { x: -5., y: 20. });
        assert_eq!(r, Rect { x: -5., y: 20., w: 15., h: 20. });
        assert!(intersects(r, Rect { x: 0., y: 0., w: 100., h: 25. }));
        assert!(!intersects(r, Rect { x: 11., y: 0., w: 100., h: 100. }));
    }
}
