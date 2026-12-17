use crate::Ctx;
use anyhow::{Context as _, Result, bail};
use brain_core::{
    Board, BoardId, Edge, FILE_SIZE, Form, Hue, IMAGE_SIZE, LINK_SIZE, NOTE_SIZE, Node, NodeId, NodeKind, Origin, Rect, SHAPE_SIZE, Shot,
    group_rect_around,
};
use serde::Deserialize;
use serde_json::{Value, json};

pub enum ToolError {
    Unknown,
    Failed(anyhow::Error),
}

type Handler = Box<dyn Fn(&mut Ctx, Value) -> Result<Value>>;

/// What a tool does to the canvas.
enum Effect {
    Read,
    /// Makes a board. No node changes, so there is nothing to show or undo.
    Board,
    /// Changes nodes. The change is logged as activity under this summary.
    Nodes(Summary),
}

type Summary = fn(&Change) -> String;

/// A finished write, for its summary.
struct Change<'a> {
    args: &'a Value,
    result: &'a Value,
    /// The nodes the arguments name, as they were before.
    named: &'a [Node],
}

impl Change<'_> {
    /// The node the tool returned.
    fn made(&self) -> String {
        name(self.result["title"].as_str().unwrap_or_default(), self.result["kind"].as_str().unwrap_or("node"))
    }

    /// The node the argument `key` names.
    fn arg(&self, key: &str) -> String {
        match self.named.iter().find(|n| self.args[key] == n.id.0) {
            Some(n) => name(&n.title, kind_source(n).0),
            None => name("", "node"),
        }
    }
}

fn name(title: &str, kind: &str) -> String {
    if title.trim().is_empty() { format!("an untitled {kind}") } else { format!("“{}”", title.trim()) }
}

struct Tool {
    name: &'static str,
    description: &'static str,
    schema: Value,
    effect: Effect,
    handler: Handler,
}

impl Tool {
    fn with(mut self, effect: Effect) -> Self {
        self.effect = effect;
        self
    }
}

/// The single table behind both `tools/list` and `tools/call`.
pub struct Registry {
    tools: Vec<Tool>,
}

/// Parses the raw arguments into `A` at the boundary, so handlers see typed input.
fn tool<A: for<'de> Deserialize<'de> + 'static>(
    name: &'static str,
    description: &'static str,
    schema: Value,
    f: fn(&mut Ctx, A) -> Result<Value>,
) -> Tool {
    Tool {
        name,
        description,
        schema,
        effect: Effect::Read,
        handler: Box::new(move |ctx, raw| {
            let args = serde_json::from_value(raw).context("invalid arguments")?;
            f(ctx, args)
        }),
    }
}

impl Registry {
    pub fn list(&self) -> Vec<Value> {
        self.tools
            .iter()
            .map(|t| json!({"name": t.name, "description": t.description, "inputSchema": t.schema}))
            .collect()
    }

    pub fn call(&self, ctx: &mut Ctx, name: &str, args: Value) -> Result<Value, ToolError> {
        let tool = self.tools.iter().find(|t| t.name == name).ok_or(ToolError::Unknown)?;
        match tool.effect {
            Effect::Read | Effect::Board => (tool.handler)(ctx, args),
            Effect::Nodes(summary) => logged(ctx, summary, &tool.handler, args),
        }
        .map_err(ToolError::Failed)
    }

    pub fn new() -> Self {
        let connect_to = json!({
            "type": "array",
            "description": "Existing nodes this one relates to. Each becomes an edge from the new node to that id.",
            "items": {"type": "object", "properties": {
                "id": {"type": "string"},
                "label": {"type": "string", "description": "Short relation, e.g. 'depends on', 'contradicts', 'example of'."}
            }, "required": ["id"]}
        });
        let near = json!({"type": "string", "description": "Node id to place the new node beside, in free space (it prefers the right). Use the main node it relates to. The new node goes on that node's board."});
        let board = json!({"type": "string", "description": "Board name (case-insensitive) or id. Omit to use the board the user has open in the app. Ignored when `near` is given."});
        let color = json!({"type": "string", "enum": ["yellow", "blue", "purple", "orange", "pink", "green"], "description": "Fill color. Omit to let the app pick one."});
        let inbox = json!({"type": "boolean", "description": "Put the node in the user's inbox to sort later instead of on a board. Use when it is not clear where it belongs. Ignores near and board."});
        Self {
            tools: vec![
                tool("search", "Search the user's Brainstorm canvas across all boards (titles, bodies, urls, paths, and the text of saved pages, tweets and PDFs). Every word must match the start of a word in the node, accents ignored; titles rank first. The snippet marks matches in **bold**. Always search before creating a node so you extend existing ideas instead of duplicating them.",
                    json!({"type": "object", "properties": {
                        "query": {"type": "string"},
                        "limit": {"type": "integer", "default": 20}
                    }, "required": ["query"]}), search),
                tool("get_node", "Read one node on any board in full (complete markdown body) plus its neighbors. A link or PDF file also returns `content`, the readable text of the page, tweet or PDF it points at (cut at 20000 characters, with `content_truncated: true`), so you can read what a saved page says without opening it. It is absent while the capture is pending or when none could be read. Neighbors: id, title, edge label and direction (out = this node points at it, in = it points at this node). `via: \"mention\"` marks an edge made by a `[[Title]]` in the body.",
                    json!({"type": "object", "properties": {"id": {"type": "string"}}, "required": ["id"]}), get_node),
                tool("get_neighborhood", "Read the context around one node without loading the whole board: the nodes within `depth` hops (default 2, max 3) of it, each with kind, title, `distance` (0 is the node itself) and a short body preview, plus the edges between them. Edges count in either direction. A group and each node it frames are one hop apart; nodes reached that way are marked `via: \"group\"`. Prefer it to list_nodes on a big board and to repeated get_node calls; use get_node when you need a node's full body. Capped at 60 nodes, nearest first; `truncated` is true when it cut some off.",
                    json!({"type": "object", "properties": {
                        "node": {"type": "string", "description": "Id of the node to center on."},
                        "depth": {"type": "integer", "default": 2, "minimum": 1, "maximum": 3}
                    }, "required": ["node"]}), get_neighborhood),
                tool("list_nodes", "The map of one board: every node (id, kind, title) and every edge on it. Defaults to the board the user has open in the app. Call this first in a session to learn what exists and what to link new ideas to.",
                    json!({"type": "object", "properties": {"board": board.clone()}}), list_nodes),
                tool("list_boards", "Every board (a separate canvas): id, name, node count, and which one the user has open in the app (`active`). New nodes go on the active board unless you pass `board`.",
                    json!({"type": "object", "properties": {}}), list_boards),
                tool("create_board", "Create a new, empty board. It does not switch the board the user has open; pass its name as `board` to add nodes to it.",
                    json!({"type": "object", "properties": {"name": {"type": "string"}}, "required": ["name"]}), create_board)
                    .with(Effect::Board),
                tool(
                    "create_note",
                    concat!(
                        "Add a note to the canvas. Keep notes atomic: one idea per note, a specific title that states the idea, a short markdown body. ",
                        "The body is markdown: fenced code blocks render as code and `- [ ]` / `- [x]` items render as a clickable checklist. ",
                        "Writing `[[Exact Title]]` in the body links this note to the node with that title on the same board automatically. ",
                        "Connect it to related notes with connect_to (labelled edges) instead of cramming ideas together. Search first to avoid duplicates."
                    ),
                    json!({"type": "object", "properties": {
                        "title": {"type": "string"},
                        "body": {"type": "string", "description": "Markdown."},
                        "color": color.clone(),
                        "connect_to": connect_to.clone(),
                        "near": near.clone(),
                        "board": board.clone(),
                        "inbox": inbox.clone()
                    }, "required": ["title", "body"]}), create_note)
                    .with(Effect::Nodes(|c| format!("Created {}", c.made()))),
                tool(
                    "create_shape",
                    concat!(
                        "Add a shape to the canvas, like a FigJam shape: a rectangle, rounded rectangle, ellipse or diamond with a short label centered inside. ",
                        "Use shapes for diagrams and flows, with connect_to for the arrows: a diamond for a decision, an ellipse for a start or an end, a rectangle for a step. ",
                        "The text is only a few words; anything longer belongs in a note. A shape has no body. ",
                        "Give it x and y to put it at an exact spot, or near, board or inbox as with a note."
                    ),
                    json!({"type": "object", "properties": {
                        "form": {"type": "string", "enum": ["rect", "rounded", "ellipse", "diamond"]},
                        "title": {"type": "string", "description": "The text inside the shape. May be empty."},
                        "color": color.clone(),
                        "x": {"type": "number", "description": "Left edge on the board. Give both x and y, or neither."},
                        "y": {"type": "number", "description": "Top edge on the board."},
                        "w": {"type": "number", "description": "Width. Defaults to 160."},
                        "h": {"type": "number", "description": "Height. Defaults to 96."},
                        "connect_to": connect_to.clone(),
                        "near": near.clone(),
                        "board": board.clone(),
                        "inbox": inbox.clone()
                    }, "required": ["form", "title"]}), create_shape)
                    .with(Effect::Nodes(|c| format!("Created shape {}", c.made()))),
                tool("add_link", "Save a web page as a link node. The page screenshot, title and readable text are captured in the background (read the text with get_node); a YouTube video gets its thumbnail and title, a tweet its text, and a PDF a thumbnail and its text. Put why it matters in `note` (markdown), and connect it to the ideas it supports.",
                    json!({"type": "object", "properties": {
                        "url": {"type": "string"},
                        "title": {"type": "string", "description": "Optional. Omit to use the page's own title."},
                        "note": {"type": "string", "description": "Markdown annotation: what this page says and why it is here."},
                        "connect_to": connect_to.clone(),
                        "near": near.clone(),
                        "board": board.clone(),
                        "inbox": inbox.clone()
                    }, "required": ["url"]}), add_link)
                    .with(Effect::Nodes(|c| format!("Added link {}", c.made()))),
                tool("add_image", "Add an image to the canvas. Pass exactly one of `url` (downloaded in the background) or `path` (a local image file, copied into the brain). `title` is an optional caption.",
                    json!({"type": "object", "properties": {
                        "url": {"type": "string", "description": "Web address of the image."},
                        "path": {"type": "string", "description": "Absolute path of a local image file (png, jpg, gif, webp)."},
                        "title": {"type": "string", "description": "Optional caption."},
                        "connect_to": connect_to.clone(),
                        "near": near.clone(),
                        "board": board.clone(),
                        "inbox": inbox.clone()
                    }}), add_image)
                    .with(Effect::Nodes(|_| "Added image".to_owned())),
                tool("add_file", "Reference a file on disk as a file node. The file is never copied. A Quick Look thumbnail is generated in the background when macOS has one.",
                    json!({"type": "object", "properties": {
                        "path": {"type": "string", "description": "Absolute path of the file."},
                        "title": {"type": "string", "description": "Optional. Defaults to the file name."},
                        "connect_to": connect_to,
                        "near": near,
                        "board": board.clone(),
                        "inbox": inbox
                    }, "required": ["path"]}), add_file)
                    .with(Effect::Nodes(|c| format!("Added file {}", c.made()))),
                tool("create_group", "Frame existing nodes in a titled group, like Cmd+G in the app. The group is sized to enclose the given nodes and goes on their board; they must all be on one board. A group contains every node that lies fully inside it.",
                    json!({"type": "object", "properties": {
                        "title": {"type": "string"},
                        "node_ids": {"type": "array", "items": {"type": "string"}, "description": "Nodes to enclose. At least one."},
                        "board": {"type": "string", "description": "Board name (case-insensitive) or id the nodes must be on. Optional: defaults to the nodes' board."}
                    }, "required": ["title", "node_ids"]}), create_group)
                    .with(Effect::Nodes(grouped)),
                tool("update_node", "Edit a node on any board. On a shape only `title` (its text), `color` and `form` apply. `body` replaces the whole body; `append` adds a new paragraph to the end (prefer it when extending an existing note). Writing `[[Exact Title]]` in the body links to the node with that title on the same board automatically; removing it removes that edge.",
                    json!({"type": "object", "properties": {
                        "id": {"type": "string"},
                        "title": {"type": "string"},
                        "body": {"type": "string"},
                        "append": {"type": "string"},
                        "color": {"type": "string", "enum": ["yellow", "blue", "purple", "orange", "pink", "green", "auto"], "description": "Notes and shapes only. `auto` hands the choice back to the app."},
                        "form": {"type": "string", "enum": ["rect", "rounded", "ellipse", "diamond"], "description": "Shapes only: the outline."}
                    }, "required": ["id"]}), update_node)
                    .with(Effect::Nodes(|c| format!("Edited {}", c.made()))),
                tool("set_cover", "Give a note a cover: a picture shown edge to edge above its title, on its card and at the top of its page, like a book's cover. `path` is a local image file, copied into the brain. Omit `path` to take the cover away.",
                    json!({"type": "object", "properties": {
                        "id": {"type": "string", "description": "The note."},
                        "path": {"type": "string", "description": "Absolute path of a local image file (png, jpg, gif, webp). Omit to remove the cover."}
                    }, "required": ["id"]}), set_cover)
                    .with(Effect::Nodes(covered)),
                tool("connect", "Link two existing nodes on the same board with an optional label describing the relation. Connecting an existing pair updates the label (and turns a mention edge into a drawn one).",
                    json!({"type": "object", "properties": {
                        "from": {"type": "string"}, "to": {"type": "string"}, "label": {"type": "string"}
                    }, "required": ["from", "to"]}), connect)
                    .with(Effect::Nodes(|c| format!("Connected {} to {}", c.arg("from"), c.arg("to")))),
                tool("disconnect", "Remove the edge between two nodes (either direction).",
                    json!({"type": "object", "properties": {"from": {"type": "string"}, "to": {"type": "string"}}, "required": ["from", "to"]}), disconnect)
                    .with(Effect::Nodes(|c| format!("Disconnected {} from {}", c.arg("from"), c.arg("to")))),
                tool("delete_node", "Delete a node and its edges. It waits in the user's Trash for 30 days. Only do this when the user asks or the node is a clear duplicate.",
                    json!({"type": "object", "properties": {"id": {"type": "string"}}, "required": ["id"]}), delete_node)
                    .with(Effect::Nodes(|c| format!("Deleted {}", c.arg("id")))),
            ],
        }
    }
}

/// The node ids a write's arguments name.
fn named_ids(args: &Value) -> Vec<NodeId> {
    let one = ["id", "from", "to"].into_iter().map(|key| &args[key]);
    let many = args["node_ids"].as_array().into_iter().flatten();
    let linked = args["connect_to"].as_array().into_iter().flatten().map(|link| &link["id"]);
    one.chain(many).chain(linked).filter_map(Value::as_str).map(nid).collect()
}

/// Runs a write and logs what it changed, so the app can show it and undo it.
fn logged(ctx: &mut Ctx, summary: Summary, handler: &Handler, args: Value) -> Result<Value> {
    let ids = named_ids(&args);
    let named = ids.iter().filter_map(|id| ctx.store.node(id).transpose()).collect::<Result<Vec<_>>>()?;
    let before = ctx.store.snapshot(&ids)?;
    let result = handler(ctx, args.clone())?;
    let before = before.with_absent(result["id"].as_str().map(nid));
    let log = || -> Result<()> {
        let after = ctx.store.snapshot(before.ids())?;
        if after != before
            && let Some(board) = after.board().or_else(|| before.board())
        {
            let change = Change { args: &args, result: &result, named: &named };
            ctx.store.log_activity(&board, &summary(&change), &before, &after)?;
        }
        Ok(())
    };
    // The write is done; Claude should hear that, logged or not.
    if let Err(e) = log() {
        eprintln!("activity not logged: {e:#}");
    }
    Ok(result)
}

fn grouped(c: &Change) -> String {
    let n = c.args["node_ids"].as_array().map_or(0, Vec::len);
    format!("Grouped {n} {} in {}", if n == 1 { "note" } else { "notes" }, c.made())
}

fn covered(c: &Change) -> String {
    let verb = if c.args["path"].is_null() { "Removed the cover of" } else { "Set the cover of" };
    format!("{verb} {}", c.made())
}

#[derive(Deserialize)]
struct Link {
    id: String,
    label: Option<String>,
}

#[derive(Deserialize)]
struct Placement {
    #[serde(default)]
    connect_to: Vec<Link>,
    near: Option<String>,
    board: Option<String>,
    #[serde(default)]
    inbox: bool,
}

fn nid(s: &str) -> NodeId {
    NodeId(s.to_owned())
}

fn require(ctx: &Ctx, id: &str) -> Result<Node> {
    ctx.store.node(&nid(id))?.with_context(|| format!("node {id} not found"))
}

fn resolve_board(ctx: &Ctx, key: &str) -> Result<BoardId> {
    let key = key.trim();
    let boards = ctx.store.boards()?;
    boards
        .iter()
        .find(|b| b.id.0 == key)
        .or_else(|| boards.iter().find(|b| b.name.to_lowercase() == key.to_lowercase()))
        .map(|b| b.id.clone())
        .with_context(|| {
            let names: Vec<&str> = boards.iter().map(|b| b.name.as_str()).collect();
            format!("board {key:?} not found (boards: {})", names.join(", "))
        })
}

fn use_board_arg(ctx: &mut Ctx, key: Option<&str>) -> Result<()> {
    if let Some(key) = key {
        let board = resolve_board(ctx, key)?;
        ctx.store.use_board(&board)?;
    }
    Ok(())
}

fn board_name<'a>(boards: &'a [Board], id: &BoardId) -> Option<&'a str> {
    if id.is_inbox() {
        return Some("Inbox");
    }
    boards.iter().find(|b| &b.id == id).map(|b| b.name.as_str())
}

fn preview_text(body: &str) -> String {
    let s: String = body.chars().take(200).collect();
    if body.chars().count() > 200 { format!("{s}...") } else { s }
}

/// The kind string, and the url or path the node points at.
fn kind_source(n: &Node) -> (&'static str, Option<String>) {
    match &n.kind {
        NodeKind::Note => ("note", None),
        NodeKind::Link { url, .. } => ("link", Some(url.clone())),
        NodeKind::Image { url, .. } => ("image", url.clone()),
        NodeKind::File { path, .. } => ("file", Some(path.to_string_lossy().into_owned())),
        NodeKind::Group => ("group", None),
        NodeKind::Shape { .. } => ("shape", None),
    }
}

/// `auto` and nothing both leave the color to the app.
fn parse_color(color: Option<&str>) -> Result<Option<Hue>> {
    match color {
        None | Some("auto") => Ok(None),
        Some(name) => {
            let all: Vec<&str> = Hue::ALL.iter().map(|h| h.as_str()).collect();
            Hue::parse(name).map(Some).with_context(|| format!("color {name:?} is not one of {} (or auto)", all.join(", ")))
        }
    }
}

fn parse_form(form: &str) -> Result<Form> {
    let all: Vec<&str> = Form::ALL.iter().map(|f| f.as_str()).collect();
    Form::parse(form).with_context(|| format!("form {form:?} is not one of {}", all.join(", ")))
}

fn brief(boards: &[Board], n: &Node) -> Value {
    let (kind, source) = kind_source(n);
    let mut v = json!({"id": n.id, "kind": kind, "title": n.title, "source": source, "board": board_name(boards, &n.board)});
    if let NodeKind::Shape { form } = n.kind {
        v["form"] = json!(form);
    }
    if matches!(n.kind, NodeKind::Note | NodeKind::Shape { .. }) {
        v["color"] = n.color.map_or(json!("auto"), |h| json!(h));
    }
    if matches!(&n.kind, NodeKind::File { path, .. } if !path.exists()) {
        v["missing"] = json!(true);
    }
    v
}

fn edge(e: &Edge) -> Value {
    let mut v = json!({"from": e.from, "to": e.to, "label": e.label});
    if e.mention {
        v["via"] = json!("mention");
    }
    v
}

fn preview(shot: &Shot) -> &'static str {
    match shot {
        Shot::Pending => "pending",
        Shot::Capturing => "capturing",
        Shot::Ready { .. } => "ready",
        Shot::NoPicture => "no_picture",
        Shot::Failed { .. } => "failed",
    }
}

/// How much of a page's text `get_node` returns: enough to read, not enough to flood a context.
const CONTENT_LIMIT: usize = 20_000;

fn full(ctx: &Ctx, n: &Node) -> Result<Value> {
    let mut v = brief(&ctx.store.boards()?, n);
    v["body"] = json!(n.body);
    if let Some(content) = &n.content {
        let cut = content.char_indices().nth(CONTENT_LIMIT).map(|(i, _)| i);
        v["content"] = json!(&content[..cut.unwrap_or(content.len())]);
        if cut.is_some() {
            v["content_truncated"] = json!(true);
        }
    }
    match &n.kind {
        NodeKind::Link { shot, .. } | NodeKind::Image { shot, .. } | NodeKind::File { shot, .. } => {
            v["preview"] = json!(preview(shot));
        }
        NodeKind::Group => v["children"] = json!(ctx.store.graph_of(&n.board)?.nodes.iter().filter(|c| n.frames(c)).map(|c| &c.id).collect::<Vec<_>>()),
        NodeKind::Shape { .. } => {}
        NodeKind::Note => {
            if let Some(cover) = &n.cover {
                v["cover"] = json!(cover);
            }
        }
    }
    Ok(v)
}

fn place(ctx: &mut Ctx, p: &Placement, size: (f32, f32)) -> Result<Option<(f32, f32)>> {
    let at = match &p.near {
        _ if p.inbox => {
            ctx.store.use_board(&BoardId::inbox())?;
            None
        }
        Some(id) => {
            let anchor = require(ctx, id)?;
            ctx.store.use_board(&anchor.board)?;
            Some(ctx.store.free_spot_near(&anchor.id, size)?)
        }
        None => {
            use_board_arg(ctx, p.board.as_deref())?;
            None
        }
    };
    for l in &p.connect_to {
        if &require(ctx, &l.id)?.board != ctx.store.board() {
            bail!("node {} is on another board; nodes can only connect within one board", l.id);
        }
    }
    Ok(at)
}

fn attach(ctx: &Ctx, node: &Node, links: &[Link]) -> Result<()> {
    for l in links {
        ctx.store.connect(&node.id, &nid(&l.id), l.label.as_deref())?;
    }
    Ok(())
}

#[derive(Deserialize)]
struct SearchArgs {
    query: String,
    limit: Option<usize>,
}

fn search(ctx: &mut Ctx, a: SearchArgs) -> Result<Value> {
    let hits = ctx.store.search(&a.query, a.limit.unwrap_or(20))?;
    let boards = ctx.store.boards()?;
    Ok(Value::Array(
        hits.iter()
            .map(|h| {
                let mut v = brief(&boards, &h.node);
                v["snippet"] = json!(if h.snippet.is_empty() {
                    preview_text(&h.node.body)
                } else {
                    h.snippet.replace([brain_core::MATCH_START, brain_core::MATCH_END], "**")
                });
                v
            })
            .collect(),
    ))
}

#[derive(Deserialize)]
struct IdArgs {
    id: String,
}

fn get_node(ctx: &mut Ctx, a: IdArgs) -> Result<Value> {
    let node = require(ctx, &a.id)?;
    ctx.store.use_board(&node.board)?;
    let graph = ctx.store.graph()?;
    let title_of = |id: &NodeId| graph.nodes.iter().find(|n| &n.id == id).map(|n| n.title.clone());
    let neighbors: Vec<Value> = graph
        .edges
        .iter()
        .filter_map(|e| {
            let (other, dir) = if e.from == node.id {
                (&e.to, "out")
            } else if e.to == node.id {
                (&e.from, "in")
            } else {
                return None;
            };
            let mut v = json!({"id": other, "title": title_of(other), "label": e.label, "direction": dir});
            if e.mention {
                v["via"] = json!("mention");
            }
            Some(v)
        })
        .collect();
    let mut v = full(ctx, &node)?;
    v["neighbors"] = json!(neighbors);
    Ok(v)
}

#[derive(Deserialize)]
struct NeighborhoodArgs {
    node: String,
    depth: Option<usize>,
}

const NEIGHBORHOOD_CAP: usize = 60;

fn get_neighborhood(ctx: &mut Ctx, a: NeighborhoodArgs) -> Result<Value> {
    let center = require(ctx, &a.node)?;
    ctx.store.use_board(&center.board)?;
    let boards = ctx.store.boards()?;
    let g = ctx.store.graph()?;
    let depth = a.depth.unwrap_or(2).clamp(1, 3);

    let by_edge = |id: &NodeId| -> Vec<&NodeId> {
        g.edges.iter().filter_map(|e| if &e.from == id { Some(&e.to) } else if &e.to == id { Some(&e.from) } else { None }).collect()
    };
    let by_group = |id: &NodeId| -> Vec<&NodeId> {
        let Some(node) = g.nodes.iter().find(|n| &n.id == id) else { return Vec::new() };
        g.nodes.iter().filter(|n| node.frames(n) || n.frames(node)).map(|n| &n.id).collect()
    };

    let mut seen: Vec<(NodeId, usize, bool)> = vec![(center.id.clone(), 0, false)];
    let mut truncated = false;
    let mut next = 0;
    while next < seen.len() {
        let (id, dist, _) = seen[next].clone();
        next += 1;
        if dist == depth {
            continue;
        }
        let edge_hops = by_edge(&id).into_iter().map(|o| (o, false));
        let group_hops = by_group(&id).into_iter().map(|o| (o, true));
        for (other, via_group) in edge_hops.chain(group_hops) {
            if seen.iter().any(|(s, ..)| s == other) {
                continue;
            }
            if seen.len() == NEIGHBORHOOD_CAP {
                truncated = true;
                continue;
            }
            seen.push((other.clone(), dist + 1, via_group));
        }
    }

    let included = |id: &NodeId| seen.iter().any(|(s, ..)| s == id);
    let nodes: Vec<Value> = seen
        .iter()
        .filter_map(|(id, dist, via_group)| {
            let n = g.nodes.iter().find(|n| &n.id == id)?;
            let mut v = json!({"id": n.id, "kind": kind_source(n).0, "title": n.title, "distance": dist, "preview": preview_text(&n.body)});
            if *via_group {
                v["via"] = json!("group");
            }
            Some(v)
        })
        .collect();
    let edges: Vec<Value> = g.edges.iter().filter(|e| included(&e.from) && included(&e.to)).map(edge).collect();
    Ok(json!({"center": center.id, "board": board_name(&boards, &center.board), "nodes": nodes, "edges": edges, "truncated": truncated}))
}

#[derive(Deserialize)]
struct BoardArg {
    board: Option<String>,
}

fn list_nodes(ctx: &mut Ctx, a: BoardArg) -> Result<Value> {
    use_board_arg(ctx, a.board.as_deref())?;
    let boards = ctx.store.boards()?;
    let g = ctx.store.graph()?;
    Ok(json!({
        "board": board_name(&boards, ctx.store.board()),
        "nodes": g.nodes.iter().map(|n| brief(&boards, n)).collect::<Vec<_>>(),
        "edges": g.edges.iter().map(edge).collect::<Vec<_>>(),
    }))
}

fn list_boards(ctx: &mut Ctx, _: Value) -> Result<Value> {
    let active = ctx.store.active_board()?;
    let boards = ctx.store.boards()?;
    let rows = boards
        .iter()
        .map(|b| Ok(json!({"id": b.id, "name": b.name, "nodes": ctx.store.board_size(&b.id)?, "active": b.id == active})))
        .collect::<Result<Vec<_>>>()?;
    Ok(Value::Array(rows))
}

#[derive(Deserialize)]
struct CreateBoard {
    name: String,
}

fn create_board(ctx: &mut Ctx, a: CreateBoard) -> Result<Value> {
    let name = a.name.trim();
    if name.is_empty() {
        bail!("name is empty");
    }
    if ctx.store.boards()?.iter().any(|b| b.name.to_lowercase() == name.to_lowercase()) {
        bail!("a board named {name:?} already exists");
    }
    let board = ctx.store.create_board(name)?;
    Ok(json!({"id": board.id, "name": board.name, "active": false}))
}

#[derive(Deserialize)]
struct CreateNote {
    title: String,
    body: String,
    color: Option<String>,
    #[serde(flatten)]
    place: Placement,
}

/// Everything the tools create is Claude's.
fn claude(ctx: &Ctx, node: Node) -> Result<Node> {
    ctx.store.set_origin(&node.id, Origin::Claude)
}

fn create_note(ctx: &mut Ctx, a: CreateNote) -> Result<Value> {
    let color = parse_color(a.color.as_deref())?;
    let at = place(ctx, &a.place, NOTE_SIZE)?;
    let node = claude(ctx, ctx.store.create_note(&a.title, &a.body, at)?)?;
    colored(ctx, &node, color)?;
    attach(ctx, &node, &a.place.connect_to)?;
    full(ctx, &require(ctx, &node.id.0)?)
}

fn colored(ctx: &Ctx, node: &Node, color: Option<Hue>) -> Result<()> {
    if color.is_some() {
        ctx.store.set_color(&node.id, color)?;
    }
    Ok(())
}

#[derive(Deserialize)]
struct CreateShape {
    form: String,
    title: String,
    color: Option<String>,
    x: Option<f32>,
    y: Option<f32>,
    w: Option<f32>,
    h: Option<f32>,
    #[serde(flatten)]
    place: Placement,
}

fn create_shape(ctx: &mut Ctx, a: CreateShape) -> Result<Value> {
    let form = parse_form(&a.form)?;
    let color = parse_color(a.color.as_deref())?;
    let (w, h) = (a.w.unwrap_or(SHAPE_SIZE.0), a.h.unwrap_or(SHAPE_SIZE.1));
    if w <= 0.0 || h <= 0.0 {
        bail!("w and h must be positive");
    }
    let spot = place(ctx, &a.place, (w, h))?;
    let at = match (a.x, a.y) {
        (Some(x), Some(y)) => Some((x, y)),
        (None, None) => spot,
        _ => bail!("give both x and y, or neither"),
    };
    let node = claude(ctx, ctx.store.create_shape(form, &a.title, at)?)?;
    if (w, h) != SHAPE_SIZE {
        ctx.store.set_rect(&node.id, Rect { w, h, ..node.rect })?;
    }
    colored(ctx, &node, color)?;
    attach(ctx, &node, &a.place.connect_to)?;
    full(ctx, &require(ctx, &node.id.0)?)
}

#[derive(Deserialize)]
struct AddLink {
    url: String,
    title: Option<String>,
    note: Option<String>,
    #[serde(flatten)]
    place: Placement,
}

fn add_link(ctx: &mut Ctx, a: AddLink) -> Result<Value> {
    let at = place(ctx, &a.place, LINK_SIZE)?;
    let node = claude(ctx, ctx.store.create_link(&a.url, a.title.as_deref(), a.note.as_deref().unwrap_or(""), at)?)?;
    attach(ctx, &node, &a.place.connect_to)?;
    spawn_capture(ctx);
    let mut v = full(ctx, &node)?;
    v["status"] = json!("Saved. The page screenshot is being captured in the background and the title will update when it finishes.");
    Ok(v)
}

fn spawn_capture(ctx: &mut Ctx) {
    let dir = ctx.store.dir().to_path_buf();
    ctx.workers.push(std::thread::spawn(move || {
        if let Err(e) = brain_core::run_capture_worker(&dir) {
            eprintln!("capture worker failed: {e:#}");
        }
    }));
}

fn retitle(ctx: &Ctx, node: Node, title: Option<&str>) -> Result<Node> {
    let Some(title) = title else { return Ok(node) };
    ctx.store.update_text(&node.id, Some(title), None)?;
    require(ctx, &node.id.0)
}

#[derive(Deserialize)]
struct AddImage {
    url: Option<String>,
    path: Option<String>,
    title: Option<String>,
    #[serde(flatten)]
    place: Placement,
}

fn add_image(ctx: &mut Ctx, a: AddImage) -> Result<Value> {
    if a.url.is_some() == a.path.is_some() {
        bail!("pass exactly one of url or path");
    }
    let at = place(ctx, &a.place, IMAGE_SIZE)?;
    let (node, downloads) = match (&a.url, &a.path) {
        (Some(url), _) => (ctx.store.create_image_url(url, at)?, true),
        (None, Some(path)) => {
            let ext = std::path::Path::new(path).extension().and_then(|e| e.to_str()).context("path has no file extension")?;
            let bytes = std::fs::read(path).with_context(|| format!("cannot read {path}"))?;
            (ctx.store.create_image(&bytes, ext, at)?, false)
        }
        (None, None) => unreachable!("checked above"),
    };
    let node = retitle(ctx, claude(ctx, node)?, a.title.as_deref())?;
    attach(ctx, &node, &a.place.connect_to)?;
    if downloads {
        spawn_capture(ctx);
    }
    full(ctx, &node)
}

#[derive(Deserialize)]
struct AddFile {
    path: String,
    title: Option<String>,
    #[serde(flatten)]
    place: Placement,
}

fn add_file(ctx: &mut Ctx, a: AddFile) -> Result<Value> {
    let at = place(ctx, &a.place, FILE_SIZE)?;
    let node = claude(ctx, ctx.store.create_file(std::path::Path::new(&a.path), at)?)?;
    let node = retitle(ctx, node, a.title.as_deref())?;
    attach(ctx, &node, &a.place.connect_to)?;
    spawn_capture(ctx);
    full(ctx, &node)
}

#[derive(Deserialize)]
struct CreateGroup {
    title: String,
    node_ids: Vec<String>,
    board: Option<String>,
}

fn create_group(ctx: &mut Ctx, a: CreateGroup) -> Result<Value> {
    let nodes = a.node_ids.iter().map(|id| require(ctx, id)).collect::<Result<Vec<_>>>()?;
    let first = nodes.first().context("node_ids is empty")?;
    let board = match &a.board {
        Some(key) => resolve_board(ctx, key)?,
        None => first.board.clone(),
    };
    if let Some(n) = nodes.iter().find(|n| n.board != board) {
        bail!("node {} is on another board; a group frames nodes on one board", n.id);
    }
    ctx.store.use_board(&board)?;
    let rects: Vec<_> = nodes.iter().map(|n| n.rect).collect();
    let rect = group_rect_around(&rects).context("node_ids is empty")?;
    let node = claude(ctx, ctx.store.create_group(&a.title, rect)?)?;
    full(ctx, &node)
}

#[derive(Deserialize)]
struct UpdateNode {
    id: String,
    title: Option<String>,
    body: Option<String>,
    append: Option<String>,
    color: Option<String>,
    form: Option<String>,
}

fn update_node(ctx: &mut Ctx, a: UpdateNode) -> Result<Value> {
    let node = require(ctx, &a.id)?;
    if a.body.is_some() && a.append.is_some() {
        bail!("pass either body or append, not both");
    }
    let body = match (a.body, a.append) {
        (Some(b), _) => Some(b),
        (None, Some(extra)) if node.body.trim().is_empty() => Some(extra),
        (None, Some(extra)) => Some(format!("{}\n\n{}", node.body.trim_end(), extra)),
        (None, None) => None,
    };
    // Parsed before anything is written, so a bad color leaves the node as it was.
    let color = a.color.as_deref().map(|c| parse_color(Some(c))).transpose()?;
    let form = a.form.as_deref().map(parse_form).transpose()?;
    if body.is_some() && matches!(node.kind, NodeKind::Shape { .. }) {
        bail!("a shape has no body; put its text in title");
    }
    ctx.store.update_text(&node.id, a.title.as_deref(), body.as_deref())?;
    if let Some(color) = color {
        ctx.store.set_color(&node.id, color)?;
    }
    if let Some(form) = form {
        ctx.store.set_form(&node.id, form)?;
    }
    ctx.store.use_board(&node.board)?;
    full(ctx, &require(ctx, &a.id)?)
}

#[derive(Deserialize)]
struct SetCover {
    id: String,
    path: Option<String>,
}

fn set_cover(ctx: &mut Ctx, a: SetCover) -> Result<Value> {
    let node = require(ctx, &a.id)?;
    ctx.store.set_cover(&node.id, a.path.as_deref().map(std::path::Path::new))?;
    full(ctx, &require(ctx, &a.id)?)
}

#[derive(Deserialize)]
struct ConnectArgs {
    from: String,
    to: String,
    label: Option<String>,
}

fn connect(ctx: &mut Ctx, a: ConnectArgs) -> Result<Value> {
    require(ctx, &a.from)?;
    require(ctx, &a.to)?;
    ctx.store.connect(&nid(&a.from), &nid(&a.to), a.label.as_deref())?;
    Ok(json!({"from": a.from, "to": a.to, "label": a.label}))
}

#[derive(Deserialize)]
struct DisconnectArgs {
    from: String,
    to: String,
}

fn disconnect(ctx: &mut Ctx, a: DisconnectArgs) -> Result<Value> {
    ctx.store.disconnect(&nid(&a.from), &nid(&a.to))?;
    Ok(json!({"disconnected": [a.from, a.to]}))
}

fn delete_node(ctx: &mut Ctx, a: IdArgs) -> Result<Value> {
    ctx.store.delete_node(&nid(&a.id))?;
    Ok(json!({"deleted": a.id}))
}
