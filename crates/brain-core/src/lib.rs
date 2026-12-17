mod capture;
pub mod export;
pub mod process;
mod store;
#[cfg(test)]
mod test_support;
pub mod update;

pub use capture::{Page, Source, capture_page, fetch_page, run_capture_worker};
pub use store::{Activity, BACKUP_DAYS, FIRST_BOARD, Hit, MATCH_END, MATCH_START, Snapshot, Store, TRASH_DAYS, Trashed};

/// Width over height of the picture at `path`, read from its header.
pub fn image_aspect(path: &Path) -> Option<f32> {
    imagesize::size(path).ok().and_then(store::aspect_of)
}

/// Width and height in pixels of the picture at `path`, read from its header.
pub fn image_size(path: &Path) -> Option<(f32, f32)> {
    let size = imagesize::size(path).ok()?;
    (size.width > 0 && size.height > 0).then(|| (size.width as f32, size.height as f32))
}

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(transparent)]
pub struct NodeId(pub String);

impl NodeId {
    pub fn new() -> Self {
        Self(uuid::Uuid::now_v7().to_string())
    }
}

impl Default for NodeId {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Display for NodeId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// A board: one canvas of its own. Every node lives on exactly one board.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(transparent)]
pub struct BoardId(pub String);

/// The id of the hidden board where new things wait to be placed.
pub const INBOX: &str = "inbox";

impl BoardId {
    pub fn new() -> Self {
        Self(uuid::Uuid::now_v7().to_string())
    }

    pub fn inbox() -> Self {
        Self(INBOX.to_owned())
    }

    pub fn is_inbox(&self) -> bool {
        self.0 == INBOX
    }
}

impl Default for BoardId {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Display for BoardId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Board {
    pub id: BoardId,
    pub name: String,
}

/// The highest slot a saved view can take: one per key from 1 to 9.
pub const VIEW_SLOTS: u8 = 9;

/// A named camera position on a board, kept in one of `VIEW_SLOTS` slots.
/// It holds the world point at the middle of the window and the zoom, so it
/// shows the same place whatever size the window is.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct View {
    pub slot: u8,
    pub name: String,
    pub x: f32,
    pub y: f32,
    pub zoom: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn center(&self) -> (f32, f32) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }

    /// Whether `inner` lies fully within this rect.
    pub fn encloses(&self, inner: Rect) -> bool {
        inner.x >= self.x
            && inner.y >= self.y
            && inner.x + inner.w <= self.x + self.w
            && inner.y + inner.h <= self.y + self.h
    }
}

/// Lifecycle of the picture a link, image or file node shows. Transitions:
/// Pending -> Capturing (a worker claims it) -> Ready | NoPicture | Failed.
/// A Capturing claim older than `CLAIM_TIMEOUT_SECS` is treated as Pending again,
/// so a crashed worker never strands a node.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Shot {
    Pending,
    Capturing,
    /// `aspect` is width / height of the image at `path`.
    Ready { path: PathBuf, aspect: f32 },
    /// Captured, and there is no picture to show: a tweet is its text.
    NoPicture,
    Failed { error: String },
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum NodeKind {
    Note,
    Link { url: String, shot: Shot },
    /// `url` is set when the image came from the web and the worker downloads it.
    /// Pasted or dropped images are copied into the data dir and start `Ready`.
    Image { url: Option<String>, shot: Shot },
    /// A reference to a file on disk, never copied. `shot` is its Quick Look thumbnail.
    File { path: PathBuf, shot: Shot },
    /// A frame. It owns every node whose rect lies fully inside its rect,
    /// computed when needed rather than stored.
    Group,
    /// A FigJam-style outline. Its only text is `title`, centered on it; `body` stays empty.
    Shape { form: Form },
}

/// The outline a shape is drawn with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Form {
    Rect,
    Rounded,
    Ellipse,
    Diamond,
}

impl Form {
    pub const ALL: [Form; 4] = [Form::Rect, Form::Rounded, Form::Ellipse, Form::Diamond];

    /// The name the database and the MCP tools use.
    pub fn as_str(self) -> &'static str {
        match self {
            Form::Rect => "rect",
            Form::Rounded => "rounded",
            Form::Ellipse => "ellipse",
            Form::Diamond => "diamond",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|f| f.as_str() == s)
    }
}

/// One of the six colors a note or shape can be given. Order matters: it matches
/// the hues the app draws (`style::STICKY_HUES` = [95, 250, 300, 55, 355, 150]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Hue {
    Yellow,
    Blue,
    Purple,
    Orange,
    Pink,
    Green,
}

impl Hue {
    pub const ALL: [Hue; 6] = [Hue::Yellow, Hue::Blue, Hue::Purple, Hue::Orange, Hue::Pink, Hue::Green];

    /// The name the database and the MCP tools use.
    pub fn as_str(self) -> &'static str {
        match self {
            Hue::Yellow => "yellow",
            Hue::Blue => "blue",
            Hue::Purple => "purple",
            Hue::Orange => "orange",
            Hue::Pink => "pink",
            Hue::Green => "green",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|h| h.as_str() == s)
    }
}

/// What a capture worker does for a claimed node, picked by the node's kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Job {
    Screenshot(String),
    Download(String),
    Thumbnail(PathBuf),
}

/// Who made a node: the user at the canvas, or Claude through Ask Claude or the MCP tools.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    #[default]
    User,
    Claude,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Node {
    pub id: NodeId,
    pub board: BoardId,
    pub kind: NodeKind,
    pub title: String,
    /// Markdown. For links it is the user's annotation about the page.
    pub body: String,
    pub rect: Rect,
    pub created_at: i64,
    pub updated_at: i64,
    /// A note's picture above its title: a file in the brain's `shots/`.
    pub cover: Option<PathBuf>,
    pub origin: Origin,
    /// The readable text of what a link or PDF file points at, for search and
    /// for Claude. Never drawn on the card; `body` stays the user's own words.
    pub content: Option<String>,
    /// A link whose address served a PDF, whatever its path says. The card
    /// tags it from this, since the url alone cannot tell.
    pub pdf: bool,
    /// The color of a note or shape. `None` is automatic: the app picks a hue from the id.
    pub color: Option<Hue>,
}

impl Node {
    /// A group's children are the other nodes that lie fully inside its rect.
    /// Membership is never stored, so the app and the MCP server always agree.
    pub fn frames(&self, other: &Node) -> bool {
        self.kind == NodeKind::Group && self.id != other.id && self.rect.encloses(other.rect)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Edge {
    pub from: NodeId,
    pub to: NodeId,
    pub label: Option<String>,
    /// Made by a `[[Title]]` in `from`'s body, and removed with it. An edge the
    /// user or Claude draws between the same pair takes it over.
    pub mention: bool,
}

/// A `[[Title]]` or `[[Title|shown text]]` in some text.
#[derive(Clone, Debug, PartialEq)]
pub struct WikiLink<'a> {
    /// The bytes of the whole link, brackets included.
    pub range: std::ops::Range<usize>,
    pub title: &'a str,
    /// The text after `|`, or the title.
    pub shown: &'a str,
}

/// The links in `text`, in order. Empty, nested and multi-line brackets are text.
pub fn wiki_links(text: &str) -> Vec<WikiLink<'_>> {
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(start) = text[at..].find("[[").map(|i| at + i) {
        let Some(end) = text[start + 2..].find("]]").map(|i| start + 2 + i) else { break };
        let inner = &text[start + 2..end];
        let (title, shown) = inner.split_once('|').unwrap_or((inner, inner));
        let (title, shown) = (title.trim(), shown.trim());
        if title.is_empty() || shown.is_empty() || inner.contains(['\n', '[']) {
            at = start + 2;
            continue;
        }
        found.push(WikiLink { range: start..end + 2, title, shown });
        at = end + 2;
    }
    found
}

/// The titles a body links to, in order, each once (case-insensitive).
pub fn mentions(body: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for link in wiki_links(body) {
        if !found.iter().any(|f| f.to_lowercase() == link.title.to_lowercase()) {
            found.push(link.title.to_owned());
        }
    }
    found
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Graph {
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
}

/// Clear space kept between a placed node and its neighbors.
pub const GAP: f32 = 40.0;
/// How many slots out from the anchor `free_spot_near` looks, each way.
const SEARCH_STEPS: i32 = 12;

fn overlaps(a: Rect, b: Rect) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

/// Top-left for a node of `size` beside `anchor`, clear of `occupied` by `GAP`.
/// Slots form a grid whose cells are one node plus `GAP`, with column 0 just
/// right of the anchor and row 0 level with its top. The slot nearest the
/// anchor's right-edge midpoint wins; ties prefer below, then the right.
/// Falls back to the right of the anchor when the whole grid is taken.
pub fn free_spot_near(occupied: &[Rect], anchor: Rect, size: (f32, f32)) -> (f32, f32) {
    let (w, h) = size;
    let origin = (anchor.x + anchor.w + GAP, anchor.y);
    let from = (anchor.x + anchor.w, anchor.y + anchor.h / 2.0);
    let slot = |(col, row): (i32, i32)| {
        let (x, y) = (origin.0 + col as f32 * (w + GAP), origin.1 + row as f32 * (h + GAP));
        Rect { x, y, w, h }
    };
    let clear = |r: Rect| {
        let padded = |o: &Rect| Rect { x: o.x - GAP, y: o.y - GAP, w: o.w + 2.0 * GAP, h: o.h + 2.0 * GAP };
        !overlaps(r, anchor) && !occupied.iter().any(|o| overlaps(r, padded(o)))
    };
    let distance = |r: Rect| (r.x - from.0).hypot(r.y + h / 2.0 - from.1);
    let steps = -SEARCH_STEPS..=SEARCH_STEPS;
    steps
        .clone()
        .flat_map(|col| steps.clone().map(move |row| (col, row)))
        .filter(|&cell| clear(slot(cell)))
        .min_by(|&a, &b| {
            let rank = |(col, row): (i32, i32)| (row.abs(), -row, -col);
            distance(slot(a)).total_cmp(&distance(slot(b))).then(rank(a).cmp(&rank(b)))
        })
        .map_or((anchor.x + anchor.w + 60.0, anchor.y), |cell| {
            let r = slot(cell);
            (r.x, r.y)
        })
}

/// The frame that encloses `rects` with `GROUP_PAD` on the sides and bottom and
/// `GROUP_HEADER` on top. `None` when there is nothing to enclose.
pub fn group_rect_around(rects: &[Rect]) -> Option<Rect> {
    let min = |f: fn(&Rect) -> f32| rects.iter().map(f).reduce(f32::min);
    let max = |f: fn(&Rect) -> f32| rects.iter().map(f).reduce(f32::max);
    let (left, top) = (min(|r| r.x)?, min(|r| r.y)?);
    let (right, bottom) = (max(|r| r.x + r.w)?, max(|r| r.y + r.h)?);
    Some(Rect {
        x: left - GROUP_PAD,
        y: top - GROUP_HEADER,
        w: right - left + 2.0 * GROUP_PAD,
        h: bottom - top + GROUP_HEADER + GROUP_PAD,
    })
}

pub const NOTE_SIZE: (f32, f32) = (280.0, 180.0);
/// A new shape: wider than tall, like the ones FigJam starts with.
pub const SHAPE_SIZE: (f32, f32) = (160.0, 96.0);
pub const LINK_SIZE: (f32, f32) = (320.0, 260.0);
/// A pending image has no aspect yet; a ready one is this wide and as tall as its aspect needs.
pub const IMAGE_SIZE: (f32, f32) = (320.0, 200.0);
/// As drawn with a square thumbnail, the usual Quick Look shape, so a file
/// placed before its thumbnail arrives does not grow onto its neighbors.
pub const FILE_SIZE: (f32, f32) = (240.0, 388.0);
/// Space a group keeps around its children on the sides and bottom.
pub const GROUP_PAD: f32 = 24.0;

/// Keeps a node that grew from `old` inside every group that framed it, so
/// fitting a card to its text never pulls it out of its group. A grown group
/// may in turn outgrow the group around it. Groups only grow here, never
/// shrink. Returns the ids of the groups whose height changed.
pub fn grow_frames(nodes: &mut [Node], id: &NodeId, old: Rect) -> Vec<NodeId> {
    let mut grown = Vec::new();
    let mut queue = vec![(id.clone(), old)];
    while let Some((id, old)) = queue.pop() {
        let Some(new) = nodes.iter().find(|n| n.id == id).map(|n| n.rect) else { continue };
        for g in nodes.iter_mut() {
            let needed = new.y + new.h + GROUP_PAD - g.rect.y;
            if g.kind != NodeKind::Group || g.id == id || !g.rect.encloses(old) || g.rect.h >= needed {
                continue;
            }
            let before = g.rect;
            g.rect.h = needed;
            queue.push((g.id.clone(), before));
            if !grown.contains(&g.id) {
                grown.push(g.id.clone());
            }
        }
    }
    grown
}

/// Makes room for nodes that grew, given each one's id and rect before it
/// grew. A grown node that now covers a node it did not cover before pushes
/// that node down by as much as its bottom moved, so the gap between them
/// stays what it was. A pushed group carries everything it frames, and the
/// groups around a grown or pushed node grow to keep framing it
/// (`grow_frames`). Pushed nodes and grown groups push in turn. Nodes in
/// `fixed` (in the user's hand) never move. Returns every node this moved or
/// grew, a grown one among them when something above pushed it.
pub fn make_room(nodes: &mut [Node], grown: &[(NodeId, Rect)], fixed: &[NodeId]) -> Vec<NodeId> {
    let mut changed: Vec<NodeId> = Vec::new();
    let mark = |changed: &mut Vec<NodeId>, id: &NodeId| {
        if !changed.contains(id) {
            changed.push(id.clone());
        }
    };
    let mut queue = grown.to_vec();
    // Every push moves something down, so this only guards against a bug.
    let mut budget = 64 * (nodes.len() + 1);
    while let Some((id, old)) = queue.pop() {
        budget = budget.saturating_sub(1);
        if budget == 0 {
            break;
        }
        let before: Vec<(NodeId, Rect)> = nodes.iter().map(|n| (n.id.clone(), n.rect)).collect();
        let was = |id: &NodeId| before.iter().find(|(n, _)| n == id).map(|(_, r)| *r);
        for g in grow_frames(nodes, &id, old) {
            if let Some(r) = was(&g) {
                queue.push((g.clone(), r));
            }
            mark(&mut changed, &g);
        }
        let Some(new) = nodes.iter().find(|n| n.id == id).map(|n| n.rect) else { continue };
        let drop = (new.y + new.h) - (old.y + old.h);
        if drop <= 0.0 {
            continue;
        }
        let hit: Vec<&Node> = nodes
            .iter()
            .filter(|n| {
                n.id != id
                    && !fixed.contains(&n.id)
                    && overlaps(new, n.rect)
                    && !overlaps(old, n.rect)
                    && !(n.kind == NodeKind::Group && n.rect.encloses(old))
            })
            .collect();
        // A node inside a pushed group rides along with it, not on its own.
        let pushed: Vec<NodeId> = hit
            .iter()
            .filter(|n| !hit.iter().any(|g| g.frames(n)))
            .map(|n| n.id.clone())
            .collect();
        let mut riders: Vec<NodeId> = Vec::new();
        for p in &pushed {
            let Some(frame) = nodes.iter().find(|n| &n.id == p) else { continue };
            for n in nodes.iter().filter(|n| frame.frames(n) && n.id != id && !fixed.contains(&n.id)) {
                if !pushed.contains(&n.id) && !riders.contains(&n.id) {
                    riders.push(n.id.clone());
                }
            }
        }
        for n in nodes.iter_mut() {
            if pushed.contains(&n.id) || riders.contains(&n.id) {
                n.rect.y += drop;
            }
        }
        for p in &pushed {
            if let Some(r) = was(p) {
                queue.push((p.clone(), r));
            }
            mark(&mut changed, p);
        }
        for r in &riders {
            mark(&mut changed, r);
        }
    }
    changed
}
/// Space above the children, where the group's title row sits.
pub const GROUP_HEADER: f32 = 56.0;
pub const CLAIM_TIMEOUT_SECS: i64 = 120;

/// `$BRAIN_HOME`, else `~/Library/Application Support/brainstorm` (platform data dir).
pub fn data_dir() -> PathBuf {
    if let Some(home) = std::env::var_os("BRAIN_HOME") {
        return PathBuf::from(home);
    }
    let base = dirs::data_dir().expect("no data dir");
    adopt_old_dir(&base.join("secondbrain"), &base.join("brainstorm"))
}

/// The app was called Second Brain and kept its data in `old`. Moves that
/// folder to `new` the first time, and keeps using `old` if the move fails,
/// so a rename never shows up as an empty brain.
fn adopt_old_dir(old: &Path, new: &Path) -> PathBuf {
    if new.exists() || !old.is_dir() {
        return new.to_path_buf();
    }
    match std::fs::rename(old, new) {
        Ok(()) => new.to_path_buf(),
        Err(e) => {
            eprintln!("brainstorm: moving {} to {}: {e}", old.display(), new.display());
            old.to_path_buf()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{NOTE_SIZE, Node, NodeId, NodeKind, Rect, adopt_old_dir, free_spot_near, group_rect_around, grow_frames, make_room, overlaps};

    fn node(id: &str, kind: NodeKind, rect: Rect) -> Node {
        let id = NodeId(id.into());
        Node { id, board: Default::default(), kind, title: String::new(), body: String::new(), rect, created_at: 0, updated_at: 0, cover: None, origin: Default::default(), content: None, pdf: false, color: None }
    }

    #[test]
    fn a_card_that_grows_drags_the_bottom_of_every_group_around_it() {
        let card = Rect { x: 0.0, y: 0.0, w: 280.0, h: 180.0 };
        let inner = Rect { x: -24.0, y: -56.0, w: 328.0, h: 260.0 };
        let outer = Rect { x: -48.0, y: -112.0, w: 376.0, h: 340.0 };
        let beside = Rect { x: 400.0, y: -56.0, w: 100.0, h: 100.0 };
        let mut nodes = vec![
            node("outer", NodeKind::Group, outer),
            node("inner", NodeKind::Group, inner),
            node("beside", NodeKind::Group, beside),
            node("card", NodeKind::Note, Rect { h: 300.0, ..card }),
        ];

        let mut grown = grow_frames(&mut nodes, &NodeId("card".into()), card);
        grown.sort();

        assert_eq!(grown, vec![NodeId("inner".into()), NodeId("outer".into())]);
        assert_eq!(nodes[1].rect, Rect { h: 380.0, ..inner });
        assert_eq!(nodes[0].rect, Rect { h: 460.0, ..outer });
        assert_eq!(nodes[2].rect, beside);
        assert!(nodes[1].frames(&nodes[3]) && nodes[0].frames(&nodes[1]));
    }

    #[test]
    fn a_card_that_shrinks_leaves_its_group_alone() {
        let card = Rect { x: 0.0, y: 0.0, w: 280.0, h: 180.0 };
        let group = Rect { x: -24.0, y: -56.0, w: 328.0, h: 260.0 };
        let mut nodes = vec![node("g", NodeKind::Group, group), node("card", NodeKind::Note, Rect { h: 90.0, ..card })];
        assert!(grow_frames(&mut nodes, &NodeId("card".into()), card).is_empty());
        assert_eq!(nodes[0].rect, group);
    }

    fn id(s: &str) -> NodeId {
        NodeId(s.into())
    }

    #[test]
    fn a_card_that_grows_pushes_the_cards_below_it_and_keeps_the_gap() {
        // Two links placed 40 apart at the stored height, then fitted 88 taller.
        let first = Rect { x: 0.0, y: 0.0, w: 320.0, h: 260.0 };
        let second = Rect { x: 0.0, y: 300.0, w: 320.0, h: 260.0 };
        let third = Rect { x: 0.0, y: 600.0, w: 320.0, h: 260.0 };
        let aside = Rect { x: 400.0, y: 300.0, w: 320.0, h: 260.0 };
        let mut nodes = vec![
            node("first", NodeKind::Note, Rect { h: 348.0, ..first }),
            node("second", NodeKind::Note, second),
            node("third", NodeKind::Note, third),
            node("aside", NodeKind::Note, aside),
        ];
        let mut moved = make_room(&mut nodes, &[(id("first"), first)], &[]);
        moved.sort();
        assert_eq!(moved, [id("second"), id("third")]);
        assert_eq!(nodes[1].rect, Rect { y: 388.0, ..second });
        assert_eq!(nodes[2].rect, Rect { y: 688.0, ..third }, "the push carries on down the column");
        assert_eq!(nodes[3].rect, aside, "a card beside it stays put");
    }

    #[test]
    fn growth_leaves_alone_what_it_already_covered_and_what_the_user_holds() {
        let card = Rect { x: 0.0, y: 0.0, w: 320.0, h: 260.0 };
        let under = Rect { x: 100.0, y: 200.0, w: 100.0, h: 100.0 };
        let held = Rect { x: 0.0, y: 300.0, w: 320.0, h: 100.0 };
        let mut nodes = vec![
            node("card", NodeKind::Note, Rect { h: 400.0, ..card }),
            node("under", NodeKind::Note, under),
            node("held", NodeKind::Note, held),
        ];
        assert!(make_room(&mut nodes, &[(id("card"), card)], &[id("held")]).is_empty());
        assert_eq!((nodes[1].rect, nodes[2].rect), (under, held));
    }

    #[test]
    fn a_pushed_group_carries_its_children_and_a_framing_group_grows_instead() {
        let card = Rect { x: 0.0, y: 0.0, w: 280.0, h: 180.0 };
        let around = Rect { x: -24.0, y: -56.0, w: 328.0, h: 260.0 };
        let below = Rect { x: -24.0, y: 244.0, w: 328.0, h: 260.0 };
        let child = Rect { x: 0.0, y: 300.0, w: 280.0, h: 180.0 };
        let mut nodes = vec![
            node("around", NodeKind::Group, around),
            node("below", NodeKind::Group, below),
            node("child", NodeKind::Note, child),
            node("card", NodeKind::Note, Rect { h: 300.0, ..card }),
        ];
        let mut moved = make_room(&mut nodes, &[(id("card"), card)], &[]);
        moved.sort();
        assert_eq!(moved, [id("around"), id("below"), id("child")]);
        assert_eq!(nodes[0].rect, Rect { h: 380.0, ..around });
        // The framing group's bottom moved 120, and the group under it with it.
        assert_eq!(nodes[1].rect, Rect { y: 364.0, ..below });
        assert_eq!(nodes[2].rect, Rect { y: 420.0, ..child });
        assert!(nodes[1].frames(&nodes[2]));
    }

    #[test]
    fn the_old_data_folder_moves_once_and_a_newer_one_wins() {
        let root = tempfile::tempdir().unwrap();
        let (old, new) = (root.path().join("secondbrain"), root.path().join("brainstorm"));

        // Nothing yet: the new folder, created later by the store.
        assert_eq!(adopt_old_dir(&old, &new), new);

        std::fs::create_dir(&old).unwrap();
        std::fs::write(old.join("brain.db"), "notes").unwrap();
        assert_eq!(adopt_old_dir(&old, &new), new);
        assert_eq!(std::fs::read_to_string(new.join("brain.db")).unwrap(), "notes");
        assert!(!old.exists());

        // Both exist: the new one is never overwritten.
        std::fs::create_dir(&old).unwrap();
        assert_eq!(adopt_old_dir(&old, &new), new);
        assert!(old.exists());
    }

    #[test]
    fn mentions_are_bracketed_titles_once_each_with_aliases_dropped() {
        let body = "See [[Rust]] and [[rust]], [[GPUI|the ui crate]], [[ ]] and [[broken\nlink]] [[Last]]";
        assert_eq!(super::mentions(body), ["Rust", "GPUI", "Last"]);
        assert!(super::mentions("no links [[ here").is_empty());
        let links = super::wiki_links("a [[B|c]] d");
        assert_eq!(links, [super::WikiLink { range: 2..9, title: "B", shown: "c" }]);
    }

    const ANCHOR: Rect = Rect { x: 100.0, y: 100.0, w: 280.0, h: 180.0 };

    #[test]
    fn a_node_goes_right_of_its_anchor_then_to_the_next_free_slot() {
        assert_eq!(free_spot_near(&[], ANCHOR, NOTE_SIZE), (420.0, 100.0));

        let taken = Rect { x: 420.0, y: 100.0, w: 280.0, h: 180.0 };
        assert_eq!(free_spot_near(&[taken], ANCHOR, NOTE_SIZE), (420.0, 320.0));

        let below = Rect { x: 420.0, y: 320.0, w: 280.0, h: 180.0 };
        assert_eq!(free_spot_near(&[taken, below], ANCHOR, NOTE_SIZE), (420.0, -120.0));
    }

    #[test]
    fn a_neighbor_closer_than_the_gap_blocks_a_slot() {
        let near_miss = Rect { x: 420.0, y: 300.0, w: 100.0, h: 50.0 };
        assert_eq!(free_spot_near(&[near_miss], ANCHOR, NOTE_SIZE), (420.0, -120.0));
        let clear_of_it = Rect { x: 420.0, y: 320.0, w: 100.0, h: 50.0 };
        assert_eq!(free_spot_near(&[clear_of_it], ANCHOR, NOTE_SIZE), (420.0, 100.0));
    }

    #[test]
    fn seven_placements_near_one_anchor_never_overlap() {
        let mut occupied = vec![];
        for _ in 0..7 {
            let (x, y) = free_spot_near(&occupied, ANCHOR, NOTE_SIZE);
            let placed = Rect { x, y, w: NOTE_SIZE.0, h: NOTE_SIZE.1 };
            assert!(!overlaps(placed, ANCHOR), "{placed:?} covers the anchor");
            assert!(occupied.iter().all(|o| !overlaps(placed, *o)), "{placed:?} overlaps {occupied:?}");
            occupied.push(placed);
        }
    }

    #[test]
    fn a_group_frames_its_children_with_padding_and_a_header() {
        let rects = [
            Rect { x: 100.0, y: 100.0, w: 280.0, h: 180.0 },
            Rect { x: 420.0, y: 150.0, w: 200.0, h: 300.0 },
        ];
        assert_eq!(
            group_rect_around(&rects),
            Some(Rect { x: 76.0, y: 44.0, w: 568.0, h: 430.0 })
        );
        assert_eq!(group_rect_around(&[]), None);
    }
}
