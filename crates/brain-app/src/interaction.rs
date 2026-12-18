use crate::align::Guide;
use crate::camera::World;
use crate::minimap::Map;
use crate::tool_rail::Tool;
use brain_core::{Form, GROUP_HEADER, Node, NodeId, NodeKind, Rect};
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
        /// The lines the dragged nodes snapped to, to draw while the drag lasts.
        guides: Vec<Guide>,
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
    /// Dragging out the rect of a note or shape about to be made.
    Placing {
        tool: Tool,
        start: World,
        current: World,
    },
    /// Dragging on the minimap; `map` is held as it was at the press, so the
    /// map does not slide under the pointer as the view moves.
    Steering {
        map: Map,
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
/// The least a shape is drawn or resized to, so it can still be held and read.
pub const MIN_SHAPE_SIZE: f32 = 48.0;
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

/// What a drag of `selection` moves: the selection, plus every node framed by
/// a selected group. A group's children are the nodes fully inside its rect,
/// so a group nested in a selected one brings its own children along.
pub fn drag_set(nodes: &[Node], selection: &BTreeSet<NodeId>) -> BTreeSet<NodeId> {
    let frames: Vec<&Node> = nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Group && selection.contains(&n.id))
        .collect();
    nodes
        .iter()
        .filter(|n| {
            selection.contains(&n.id)
                || frames.iter().any(|g| g.frames(n))
        })
        .map(|n| n.id.clone())
        .collect()
}

/// Where a press takes hold of the node. A group is held by its header strip
/// only; the rest of its frame is canvas.
fn grab_area(node: &Node) -> Rect {
    match node.kind {
        NodeKind::Note | NodeKind::Shape { .. } | NodeKind::Link { .. } | NodeKind::Image { .. } | NodeKind::File { .. } => {
            node.rect
        }
        NodeKind::Group => Rect { h: node.rect.h.min(GROUP_HEADER), ..node.rect },
    }
}

/// Whether a press at `p` takes hold of the node: inside its grab area, and for
/// an ellipse or a diamond inside the outline, so its bounding corners are canvas.
fn grabs(node: &Node, p: World) -> bool {
    if !contains(grab_area(node), p) {
        return false;
    }
    let NodeKind::Shape { form } = node.kind else { return true };
    let r = node.rect;
    let (a, b) = (r.w / 2.0, r.h / 2.0);
    let (dx, dy) = ((p.x - r.x - a).abs() / a, (p.y - r.y - b).abs() / b);
    match form {
        Form::Ellipse => dx * dx + dy * dy <= 1.0,
        Form::Diamond => dx + dy <= 1.0,
        Form::Rect | Form::Rounded => true,
    }
}

/// Whether a marquee over `area` selects the node: a card when touched, a
/// group only when the whole frame is enclosed.
pub fn marquee_hits(node: &Node, area: Rect) -> bool {
    match node.kind {
        NodeKind::Note | NodeKind::Shape { .. } | NodeKind::Link { .. } | NodeKind::Image { .. } | NodeKind::File { .. } => {
            intersects(node.rect, area)
        }
        NodeKind::Group => area.encloses(node.rect),
    }
}

/// `origin` after its resize grip moved by (`dx`, `dy`). A card's height
/// follows its content, so only a group or a shape takes the vertical part.
pub fn resized(kind: &NodeKind, origin: Rect, dx: f32, dy: f32) -> Rect {
    let w = (origin.w + dx).max(MIN_NODE_SIZE.0);
    match kind {
        NodeKind::Note | NodeKind::Link { .. } | NodeKind::Image { .. } | NodeKind::File { .. } => {
            Rect { w, ..origin }
        }
        NodeKind::Group => Rect { w, h: (origin.h + dy).max(MIN_NODE_SIZE.1), ..origin },
        NodeKind::Shape { .. } => {
            Rect { w: (origin.w + dx).max(MIN_SHAPE_SIZE), h: (origin.h + dy).max(MIN_SHAPE_SIZE), ..origin }
        }
    }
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
        .find(|n| grabs(n, p))
        .map_or(Hit::Empty, |n| Hit::Node(n.id.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(id: &str, x: f32, y: f32) -> Node {
        sized(id, NodeKind::Note, Rect { x, y, w: 200., h: 100. })
    }

    fn sized(id: &str, kind: NodeKind, rect: Rect) -> Node {
        Node {
            id: NodeId(id.into()),
            board: Default::default(),
            kind,
            title: String::new(),
            body: String::new(),
            rect,
            created_at: 0,
            updated_at: 0,
            origin: Default::default(),
            cover: None,
            content: None,
            pdf: false,
            color: None,
        }
    }

    fn group(id: &str, x: f32, y: f32, w: f32, h: f32) -> Node {
        sized(id, NodeKind::Group, Rect { x, y, w, h })
    }

    fn ids(names: &[&str]) -> BTreeSet<NodeId> {
        names.iter().map(|n| id(n)).collect()
    }

    #[test]
    fn dragging_a_group_takes_what_is_fully_inside_it_and_nothing_else() {
        let nodes = [
            group("outer", 0., 0., 1000., 800.),
            group("inner", 50., 100., 400., 300.),
            node("in-inner", 100., 150.),
            node("in-outer", 600., 400.),
            node("straddles", 900., 400.),
            node("outside", 2000., 0.),
        ];
        assert_eq!(
            drag_set(&nodes, &ids(&["outer"])),
            ids(&["outer", "inner", "in-inner", "in-outer"])
        );
        assert_eq!(drag_set(&nodes, &ids(&["inner"])), ids(&["inner", "in-inner"]));
        // A child selected along with its group is moved once, and a card
        // selected on its own moves alone.
        assert_eq!(
            drag_set(&nodes, &ids(&["inner", "in-inner", "outside"])),
            ids(&["inner", "in-inner", "outside"])
        );
        assert_eq!(drag_set(&nodes, &ids(&["in-outer"])), ids(&["in-outer"]));
    }

    #[test]
    fn a_group_is_held_by_its_header_and_cards_inside_it_win() {
        let nodes = [group("g", 0., 0., 600., 400.), node("card", 50., 100.)];
        let hit = |x, y| hit_test(&nodes, World { x, y }, 1.0, |_| false);
        assert_eq!(hit(300., 20.), Hit::Node(id("g")));
        assert_eq!(hit(300., GROUP_HEADER + 1.), Hit::Empty, "the frame's body is canvas");
        assert_eq!(hit(100., 150.), Hit::Node(id("card")));
        let grip = hit_test(&nodes, World { x: 595., y: 395. }, 1.0, |n| *n == id("g"));
        assert_eq!(grip, Hit::ResizeHandle(id("g")));
    }

    #[test]
    fn a_marquee_takes_a_card_it_touches_but_a_group_only_whole() {
        let card = node("card", 100., 100.);
        let frame = group("g", 0., 0., 600., 400.);
        let touching = Rect { x: 250., y: 150., w: 100., h: 100. };
        let enclosing = Rect { x: -10., y: -10., w: 700., h: 500. };
        assert!(marquee_hits(&card, touching));
        assert!(!marquee_hits(&frame, touching));
        assert!(marquee_hits(&frame, enclosing));
    }

    #[test]
    fn a_card_resizes_in_width_and_a_group_in_both_down_to_the_minimum() {
        let origin = Rect { x: 10., y: 20., w: 300., h: 200. };
        assert_eq!(resized(&NodeKind::Note, origin, 40., 70.), Rect { w: 340., ..origin });
        assert_eq!(resized(&NodeKind::Group, origin, 40., 70.), Rect { w: 340., h: 270., ..origin });
        let shape = NodeKind::Shape { form: brain_core::Form::Ellipse };
        assert_eq!(resized(&shape, origin, 40., 70.), Rect { w: 340., h: 270., ..origin });
        assert_eq!(resized(&shape, origin, -900., -900.), Rect { w: 48., h: 48., ..origin });
        assert_eq!(
            resized(&NodeKind::Group, origin, -900., -900.),
            Rect { w: MIN_NODE_SIZE.0, h: MIN_NODE_SIZE.1, ..origin }
        );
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
    fn a_press_in_an_ellipse_corner_misses_it_and_reaches_the_node_beneath() {
        let shape = |id, form| sized(id, NodeKind::Shape { form }, Rect { x: 0., y: 0., w: 200., h: 100. });
        let ellipse = [shape("e", Form::Ellipse)];
        let hit = |nodes: &[Node], x, y| hit_test(nodes, World { x, y }, 1.0, |_| false);
        assert_eq!(hit(&ellipse, 100., 50.), Hit::Node(id("e")));
        assert_eq!(hit(&ellipse, 5., 5.), Hit::Empty);
        let diamond = [shape("d", Form::Diamond)];
        assert_eq!(hit(&diamond, 100., 50.), Hit::Node(id("d")));
        assert_eq!(hit(&diamond, 30., 15.), Hit::Empty);
        let rounded = [shape("r", Form::Rounded)];
        assert_eq!(hit(&rounded, 5., 5.), Hit::Node(id("r")));
        let stacked = [node("under", 0., 0.), shape("e", Form::Ellipse)];
        assert_eq!(hit(&stacked, 5., 5.), Hit::Node(id("under")));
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
