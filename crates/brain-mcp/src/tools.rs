use crate::Ctx;
use anyhow::{Context as _, Result, bail};
use brain_core::{LINK_SIZE, NOTE_SIZE, Node, NodeId, NodeKind, Shot};
use serde::Deserialize;
use serde_json::{Value, json};

pub enum ToolError {
    Unknown,
    Failed(anyhow::Error),
}

type Handler = Box<dyn Fn(&mut Ctx, Value) -> Result<Value>>;

struct Tool {
    name: &'static str,
    description: &'static str,
    schema: Value,
    handler: Handler,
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
        (tool.handler)(ctx, args).map_err(ToolError::Failed)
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
        let near = json!({"type": "string", "description": "Node id to place the new node beside, in free space (it prefers the right). Use the main node it relates to."});
        Self {
            tools: vec![
                tool("search", "Search the user's Brainstorm canvas (titles, bodies, urls). Always search before creating a node so you extend existing ideas instead of duplicating them.",
                    json!({"type": "object", "properties": {
                        "query": {"type": "string"},
                        "limit": {"type": "integer", "default": 20}
                    }, "required": ["query"]}), search),
                tool("get_node", "Read one node in full (complete markdown body) plus its neighbors: id, title, edge label and direction (out = this node points at it, in = it points at this node).",
                    json!({"type": "object", "properties": {"id": {"type": "string"}}, "required": ["id"]}), get_node),
                tool("list_nodes", "The map of the brain: every node (id, kind, title) and every edge. Call this first in a session to learn what exists and what to link new ideas to.",
                    json!({"type": "object", "properties": {}}), list_nodes),
                tool("create_note", "Add a note to the canvas. Keep notes atomic: one idea per note, a specific title that states the idea, a short markdown body. Connect it to related notes with connect_to (labelled edges) instead of cramming ideas together. Search first to avoid duplicates.",
                    json!({"type": "object", "properties": {
                        "title": {"type": "string"},
                        "body": {"type": "string", "description": "Markdown."},
                        "connect_to": connect_to.clone(),
                        "near": near.clone()
                    }, "required": ["title", "body"]}), create_note),
                tool("add_link", "Save a web page as a link node. The page screenshot is captured in the background and the title is fetched automatically. Put why it matters in `note` (markdown), and connect it to the ideas it supports.",
                    json!({"type": "object", "properties": {
                        "url": {"type": "string"},
                        "title": {"type": "string", "description": "Optional. Omit to use the page's own title."},
                        "note": {"type": "string", "description": "Markdown annotation: what this page says and why it is here."},
                        "connect_to": connect_to,
                        "near": near
                    }, "required": ["url"]}), add_link),
                tool("update_node", "Edit a node. `body` replaces the whole body; `append` adds a new paragraph to the end (prefer it when extending an existing note).",
                    json!({"type": "object", "properties": {
                        "id": {"type": "string"},
                        "title": {"type": "string"},
                        "body": {"type": "string"},
                        "append": {"type": "string"}
                    }, "required": ["id"]}), update_node),
                tool("connect", "Link two existing nodes with an optional label describing the relation. Connecting an existing pair updates the label.",
                    json!({"type": "object", "properties": {
                        "from": {"type": "string"}, "to": {"type": "string"}, "label": {"type": "string"}
                    }, "required": ["from", "to"]}), connect),
                tool("disconnect", "Remove the edge between two nodes (either direction).",
                    json!({"type": "object", "properties": {"from": {"type": "string"}, "to": {"type": "string"}}, "required": ["from", "to"]}), disconnect),
                tool("delete_node", "Permanently delete a node and its edges. Only do this when the user asks or the node is a clear duplicate.",
                    json!({"type": "object", "properties": {"id": {"type": "string"}}, "required": ["id"]}), delete_node),
            ],
        }
    }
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
}

fn nid(s: &str) -> NodeId {
    NodeId(s.to_owned())
}

fn require(ctx: &Ctx, id: &str) -> Result<Node> {
    ctx.store.node(&nid(id))?.with_context(|| format!("node {id} not found"))
}

fn snippet(body: &str) -> String {
    let s: String = body.chars().take(200).collect();
    if body.chars().count() > 200 { format!("{s}...") } else { s }
}

fn kind_url(n: &Node) -> (&'static str, Option<&str>) {
    match &n.kind {
        NodeKind::Note => ("note", None),
        NodeKind::Link { url, .. } => ("link", Some(url)),
        NodeKind::Image { .. } => ("image", None),
        NodeKind::File { .. } => ("file", None),
        NodeKind::Group => ("group", None),
    }
}

fn brief(n: &Node) -> Value {
    let (kind, url) = kind_url(n);
    json!({"id": n.id, "kind": kind, "title": n.title, "url": url})
}

fn full(n: &Node) -> Value {
    let mut v = brief(n);
    v["body"] = json!(n.body);
    if let NodeKind::Link { shot, .. } = &n.kind {
        v["screenshot"] = json!(match shot {
            Shot::Pending => "pending",
            Shot::Capturing => "capturing",
            Shot::Ready { .. } => "ready",
            Shot::Failed { .. } => "failed",
        });
    }
    v
}

/// Free space beside `near`, preferring its right; `None` lets the Store pick free space.
fn position(ctx: &Ctx, near: Option<&str>, size: (f32, f32)) -> Result<Option<(f32, f32)>> {
    near.map(|id| ctx.store.free_spot_near(&nid(id), size)).transpose()
}

fn attach(ctx: &Ctx, node: &Node, links: &[Link]) -> Result<()> {
    for l in links {
        require(ctx, &l.id)?;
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
    Ok(Value::Array(
        hits.iter()
            .map(|n| {
                let mut v = brief(n);
                v["snippet"] = json!(snippet(&n.body));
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
            Some(json!({"id": other, "title": title_of(other), "label": e.label, "direction": dir}))
        })
        .collect();
    let mut v = full(&node);
    v["neighbors"] = json!(neighbors);
    Ok(v)
}

fn list_nodes(ctx: &mut Ctx, _: Value) -> Result<Value> {
    let g = ctx.store.graph()?;
    Ok(json!({
        "nodes": g.nodes.iter().map(brief).collect::<Vec<_>>(),
        "edges": g.edges.iter().map(|e| json!({"from": e.from, "to": e.to, "label": e.label})).collect::<Vec<_>>(),
    }))
}

#[derive(Deserialize)]
struct CreateNote {
    title: String,
    body: String,
    #[serde(flatten)]
    place: Placement,
}

fn create_note(ctx: &mut Ctx, a: CreateNote) -> Result<Value> {
    let at = position(ctx, a.place.near.as_deref(), NOTE_SIZE)?;
    for l in &a.place.connect_to {
        require(ctx, &l.id)?;
    }
    let node = ctx.store.create_note(&a.title, &a.body, at)?;
    attach(ctx, &node, &a.place.connect_to)?;
    Ok(full(&node))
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
    let at = position(ctx, a.place.near.as_deref(), LINK_SIZE)?;
    for l in &a.place.connect_to {
        require(ctx, &l.id)?;
    }
    let node = ctx.store.create_link(&a.url, a.title.as_deref(), a.note.as_deref().unwrap_or(""), at)?;
    attach(ctx, &node, &a.place.connect_to)?;
    let dir = ctx.store.dir().to_path_buf();
    ctx.workers.push(std::thread::spawn(move || {
        if let Err(e) = brain_core::run_capture_worker(&dir) {
            eprintln!("capture worker failed: {e:#}");
        }
    }));
    let mut v = full(&node);
    v["status"] = json!("Saved. The page screenshot is being captured in the background and the title will update when it finishes.");
    Ok(v)
}

#[derive(Deserialize)]
struct UpdateNode {
    id: String,
    title: Option<String>,
    body: Option<String>,
    append: Option<String>,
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
    ctx.store.update_text(&node.id, a.title.as_deref(), body.as_deref())?;
    Ok(full(&require(ctx, &a.id)?))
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
