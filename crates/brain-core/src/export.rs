//! A board, or part of one, written out for use elsewhere: a folder of
//! markdown with an Obsidian canvas of its layout, or a picture (PNG or PDF)
//! drawn by headless Chrome from an HTML page of the cards.

use crate::capture::chrome;
use crate::process::command;
use crate::{Edge, Form, Graph, Hue, Node, NodeId, NodeKind, Rect, Shot, wiki_links};
use anyhow::{Context, Result, bail};
use serde_json::json;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// The part of `graph` that `chosen` names, with everything a chosen group
/// frames and the edges between what is in. Nothing chosen is all of it.
pub fn scope(graph: &Graph, chosen: &[NodeId]) -> Graph {
    if chosen.is_empty() {
        return graph.clone();
    }
    let picked: Vec<&Node> = graph.nodes.iter().filter(|n| chosen.contains(&n.id)).collect();
    let nodes: Vec<Node> = graph
        .nodes
        .iter()
        .filter(|n| chosen.contains(&n.id) || picked.iter().any(|g| g.frames(n)))
        .cloned()
        .collect();
    let has = |id: &NodeId| nodes.iter().any(|n| &n.id == id);
    let edges = graph.edges.iter().filter(|e| has(&e.from) && has(&e.to)).cloned().collect();
    Graph { nodes, edges }
}

/// What a picture is saved as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Picture {
    Png,
    Pdf,
}

/// The folder for attachments inside an export.
const ATTACHMENTS: &str = "attachments";

/// Writes `graph` into a new folder `name` inside `parent`: one markdown file
/// per note, link and file, the pictures it shows under `attachments/`, and
/// `name.canvas`, which Obsidian opens as the board with its layout and its
/// connections. A folder of that name already there gets a number. Returns
/// the folder.
pub fn to_markdown(graph: &Graph, name: &str, parent: &Path) -> Result<PathBuf> {
    let folder = unused(parent, &file_name(name, "Export"), "");
    std::fs::create_dir_all(folder.join(ATTACHMENTS))?;
    let files = file_names(&graph.nodes);
    let mut copied: HashMap<PathBuf, String> = HashMap::new();
    let mut attach = |path: &Path| -> Result<String> {
        if let Some(done) = copied.get(path) {
            return Ok(done.clone());
        }
        let name = path.file_name().context("a picture with no name")?.to_string_lossy().into_owned();
        std::fs::copy(path, folder.join(ATTACHMENTS).join(&name)).with_context(|| format!("copying {}", path.display()))?;
        let relative = format!("{ATTACHMENTS}/{name}");
        copied.insert(path.to_owned(), relative.clone());
        Ok(relative)
    };

    let mut canvas_nodes = Vec::new();
    for node in &graph.nodes {
        let Rect { x, y, w, h } = node.rect;
        let mut item = json!({"id": node.id, "x": x.round(), "y": y.round(), "width": w.round(), "height": h.round()});
        let page = match &node.kind {
            NodeKind::Group => {
                item["type"] = json!("group");
                item["label"] = json!(node.title);
                None
            }
            NodeKind::Image { shot, .. } => {
                item["type"] = json!("file");
                match shot {
                    Shot::Ready { path, .. } if path.exists() => item["file"] = json!(attach(path)?),
                    _ => {
                        item["type"] = json!("text");
                        item["text"] = json!(node.title);
                    }
                }
                None
            }
            NodeKind::Shape { .. } => {
                item["type"] = json!("text");
                item["text"] = json!(node.title);
                None
            }
            NodeKind::Note => Some(note_page(node, graph, &files, &mut attach)?),
            NodeKind::Link { url, shot } => {
                let picture = match shot {
                    Shot::Ready { path, .. } if path.exists() => Some(attach(path)?),
                    _ => None,
                };
                let mut page = format!("---\nurl: {url}\n---\n\n[{}](<{url}>)\n", escape_brackets(&shown_title(node)));
                if let Some(picture) = picture {
                    let _ = write!(page, "\n![]({picture})\n");
                }
                if !node.body.trim().is_empty() {
                    let _ = write!(page, "\n{}\n", rewrite_body(node, graph, &files, &mut attach)?);
                }
                Some(page)
            }
            NodeKind::File { path, .. } => {
                let mut page = format!("[{}](<file://{}>)\n", escape_brackets(&shown_title(node)), path.display());
                if !node.body.trim().is_empty() {
                    let _ = write!(page, "\n{}\n", node.body.trim_end());
                }
                Some(page)
            }
        };
        if let Some(mut page) = page {
            let file = format!("{}.md", files[&node.id]);
            page.push_str(&connections(node, graph, &files));
            std::fs::write(folder.join(&file), page)?;
            item["type"] = json!("file");
            item["file"] = json!(file);
        }
        if let Some(hue) = node.color {
            item["color"] = json!(canvas_color(hue));
        }
        canvas_nodes.push(item);
    }
    let canvas_edges: Vec<_> = graph
        .edges
        .iter()
        .filter_map(|e| {
            let (from, to) = (rect_of(graph, &e.from)?, rect_of(graph, &e.to)?);
            let (from_side, to_side) = sides(from, to);
            let mut edge = json!({"id": format!("{}-{}", e.from, e.to), "fromNode": e.from, "toNode": e.to, "fromSide": from_side, "toSide": to_side});
            if let Some(label) = &e.label {
                edge["label"] = json!(label);
            }
            Some(edge)
        })
        .collect();
    let canvas = json!({"nodes": canvas_nodes, "edges": canvas_edges});
    let stem = folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    std::fs::write(folder.join(format!("{stem}.canvas")), serde_json::to_string_pretty(&canvas)?)?;
    if copied.is_empty() {
        let _ = std::fs::remove_dir(folder.join(ATTACHMENTS));
    }
    Ok(folder)
}

/// A note's page: its cover, then its body with its pictures and links
/// pointing inside the export.
fn note_page(node: &Node, graph: &Graph, files: &HashMap<NodeId, String>, attach: &mut impl FnMut(&Path) -> Result<String>) -> Result<String> {
    let mut page = String::new();
    if let Some(cover) = node.cover.as_ref().filter(|c| c.exists()) {
        let _ = write!(page, "![]({})\n\n", attach(cover)?);
    }
    page.push_str(rewrite_body(node, graph, files, attach)?.trim_end());
    page.push('\n');
    Ok(page)
}

/// The body with each picture it shows copied in, and each `[[Title]]` to a
/// node in the export naming that node's file.
fn rewrite_body(node: &Node, graph: &Graph, files: &HashMap<NodeId, String>, attach: &mut impl FnMut(&Path) -> Result<String>) -> Result<String> {
    let mut body = String::with_capacity(node.body.len());
    let mut rest = node.body.as_str();
    while let Some(start) = rest.find("](<") {
        let Some(len) = rest[start + 3..].find(">)") else { break };
        let path = Path::new(&rest[start + 3..start + 3 + len]);
        body.push_str(&rest[..start]);
        if path.is_absolute() && path.exists() {
            let _ = write!(body, "]({})", attach(path)?);
        } else {
            body.push_str(&rest[start..start + 3 + len + 2]);
        }
        rest = &rest[start + 3 + len + 2..];
    }
    body.push_str(rest);

    let mut linked = String::with_capacity(body.len());
    let mut at = 0;
    for link in wiki_links(&body) {
        linked.push_str(&body[at..link.range.start]);
        let target = graph
            .nodes
            .iter()
            .find(|n| n.board == node.board && n.id != node.id && n.title.trim().eq_ignore_ascii_case(link.title))
            .and_then(|n| files.get(&n.id));
        match target {
            Some(file) if file != link.title => {
                let _ = write!(linked, "[[{file}|{}]]", link.shown);
            }
            _ => linked.push_str(&body[link.range.clone()]),
        }
        at = link.range.end;
    }
    linked.push_str(&body[at..]);
    Ok(linked)
}

/// The connections drawn from `node`, as links Obsidian's graph sees. Those
/// made by a `[[Title]]` are in the body already.
fn connections(node: &Node, graph: &Graph, files: &HashMap<NodeId, String>) -> String {
    let lines: Vec<String> = graph
        .edges
        .iter()
        .filter(|e| e.from == node.id && !e.mention)
        .filter_map(|e| {
            let target = graph.nodes.iter().find(|n| n.id == e.to)?;
            let link = match &target.kind {
                NodeKind::Image { shot: Shot::Ready { path, .. }, .. } => format!("![[{ATTACHMENTS}/{}]]", path.file_name()?.to_string_lossy()),
                NodeKind::Group | NodeKind::Shape { .. } | NodeKind::Image { .. } => return None,
                _ => format!("[[{}]]", files[&target.id]),
            };
            Some(match &e.label {
                Some(label) => format!("- {link} {label}"),
                None => format!("- {link}"),
            })
        })
        .collect();
    if lines.is_empty() { String::new() } else { format!("\n## Connections\n\n{}\n", lines.join("\n")) }
}

/// Obsidian's preset color numbers.
fn canvas_color(hue: Hue) -> &'static str {
    match hue {
        Hue::Pink => "1",
        Hue::Orange => "2",
        Hue::Yellow => "3",
        Hue::Green => "4",
        Hue::Blue => "5",
        Hue::Purple => "6",
    }
}

/// A light fill for each hue, close to what the app draws.
fn pastel(hue: Hue) -> &'static str {
    match hue {
        Hue::Yellow => "#fdf1b0",
        Hue::Blue => "#cfe2fa",
        Hue::Purple => "#e2d5f7",
        Hue::Orange => "#fbdab5",
        Hue::Pink => "#f9d3e1",
        Hue::Green => "#d1eecf",
    }
}

/// The CSS that gives a shape its outline.
fn outline(form: Form) -> &'static str {
    match form {
        Form::Rect => "border-radius:8px",
        Form::Rounded => "border-radius:22px",
        Form::Ellipse => "border-radius:50%",
        Form::Diamond => "border-radius:0;clip-path:polygon(50% 0,100% 50%,50% 100%,0 50%)",
    }
}

fn rect_of(graph: &Graph, id: &NodeId) -> Option<Rect> {
    graph.nodes.iter().find(|n| &n.id == id).map(|n| n.rect)
}

/// The sides an edge leaves and enters by: those that face each other, as the canvas draws it.
fn sides(from: Rect, to: Rect) -> (&'static str, &'static str) {
    let ((fx, fy), (tx, ty)) = (from.center(), to.center());
    let (dx, dy) = (tx - fx, ty - fy);
    match (dx.abs() >= dy.abs(), dx < 0.0, dy < 0.0) {
        (true, false, _) => ("right", "left"),
        (true, true, _) => ("left", "right"),
        (false, _, false) => ("bottom", "top"),
        (false, _, true) => ("top", "bottom"),
    }
}

/// What a node is called on its own: its title, else where it points, else what it is.
fn shown_title(node: &Node) -> String {
    let title = node.title.trim();
    if !title.is_empty() {
        return title.to_owned();
    }
    match &node.kind {
        NodeKind::Link { url, .. } => url.clone(),
        NodeKind::File { path, .. } => path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        NodeKind::Note => node.body.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("Untitled note").trim_start_matches('#').trim().to_owned(),
        NodeKind::Image { .. } => "Image".to_owned(),
        NodeKind::Group => "Group".to_owned(),
        NodeKind::Shape { .. } => "Shape".to_owned(),
    }
}

fn escape_brackets(text: &str) -> String {
    text.replace('[', "\\[").replace(']', "\\]")
}

/// `text` as a file name on every system Obsidian runs on, or `fallback`.
fn file_name(text: &str, fallback: &str) -> String {
    let clean: String = text
        .chars()
        .map(|c| if "/\\:*?\"<>|#^[]".contains(c) || c.is_control() { '-' } else { c })
        .collect();
    let clean = clean.trim().trim_start_matches('.').trim();
    let clean: String = clean.chars().take(100).collect();
    if clean.is_empty() { fallback.to_owned() } else { clean }
}

/// A file name per node with a page, unique without regard to case.
fn file_names(nodes: &[Node]) -> HashMap<NodeId, String> {
    let mut taken: Vec<String> = Vec::new();
    let mut names = HashMap::new();
    for node in nodes.iter().filter(|n| matches!(n.kind, NodeKind::Note | NodeKind::Link { .. } | NodeKind::File { .. })) {
        let base = file_name(&shown_title(node), "Untitled");
        let mut name = base.clone();
        let mut n = 2;
        while taken.contains(&name.to_lowercase()) {
            name = format!("{base} {n}");
            n += 1;
        }
        taken.push(name.to_lowercase());
        names.insert(node.id.clone(), name);
    }
    names
}

/// `parent/name<ext>`, or `parent/name 2<ext>` and on when that exists.
fn unused(parent: &Path, name: &str, ext: &str) -> PathBuf {
    let mut path = parent.join(format!("{name}{ext}"));
    let mut n = 2;
    while path.exists() {
        path = parent.join(format!("{name} {n}{ext}"));
        n += 1;
    }
    path
}

/// Room around the cards in a picture.
const MARGIN: f32 = 48.0;
/// The most pixels Chrome draws along a side of one screenshot.
const MAX_PIXELS: f32 = 16_000.0;

/// The extent of `graph`'s nodes, with `MARGIN` around it.
fn extent(graph: &Graph) -> Option<Rect> {
    let rects: Vec<Rect> = graph.nodes.iter().map(|n| n.rect).collect();
    let left = rects.iter().map(|r| r.x).reduce(f32::min)? - MARGIN;
    let top = rects.iter().map(|r| r.y).reduce(f32::min)? - MARGIN;
    let right = rects.iter().map(|r| r.x + r.w).reduce(f32::max)? + MARGIN;
    let bottom = rects.iter().map(|r| r.y + r.h).reduce(f32::max)? + MARGIN;
    Some(Rect { x: left, y: top, w: right - left, h: bottom - top })
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn file_url(path: &Path) -> String {
    let mut url = String::from("file://");
    let path = path.to_string_lossy();
    // `C:\Users\me` is `file:///C:/Users/me`.
    #[cfg(windows)]
    let path = format!("/{}", path.replace('\\', "/"));
    for b in path.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' => url.push(b as char),
            b':' if cfg!(windows) => url.push(':'),
            _ => {
                let _ = write!(url, "%{b:02X}");
            }
        }
    }
    url
}

/// The body's markdown as HTML, with its pictures loaded from disk and each
/// `[[Title]]` drawn as its words, the way the card shows it.
fn body_html(body: &str) -> String {
    let mut shown = String::with_capacity(body.len());
    let mut at = 0;
    for link in wiki_links(body) {
        let _ = write!(shown, "{}[{}](#)", &body[at..link.range.start], escape_brackets(link.shown));
        at = link.range.end;
    }
    shown.push_str(&body[at..]);
    let body = shown.replace("](<", "](<file://");
    markdown::to_html_with_options(&body, &markdown::Options::gfm()).unwrap_or_else(|_| format!("<p>{}</p>", escape(&body)))
}

/// One HTML page that draws `graph` at its own size: groups, then the
/// connections, then the cards, each where it is on the board.
pub fn to_html(graph: &Graph) -> Result<String> {
    let Some(view) = extent(graph) else { bail!("there is nothing to draw") };
    let (w, h) = (view.w.ceil(), view.h.ceil());
    let place = |r: Rect| format!("left:{}px;top:{}px;width:{}px;height:{}px", r.x - view.x, r.y - view.y, r.w, r.h);
    let mut html = String::new();
    let _ = write!(
        html,
        "<!doctype html><meta charset=utf-8><style>{STYLE}@page{{size:{w}px {h}px;margin:0}}html,body{{width:{w}px;height:{h}px}}</style><body>"
    );
    for g in graph.nodes.iter().filter(|n| n.kind == NodeKind::Group) {
        let _ = write!(html, "<div class=group style=\"{}\"><div class=group-title>{}</div></div>", place(g.rect), escape(&g.title));
    }
    let _ = write!(html, "<svg width={w} height={h}>");
    for Edge { from, to, label, .. } in &graph.edges {
        let (Some(a), Some(b)) = (rect_of(graph, from), rect_of(graph, to)) else { continue };
        let ((x0, y0), (c1x, c1y), (c2x, c2y), (x3, y3)) = curve(a, b);
        let (ox, oy) = (view.x, view.y);
        let _ = write!(
            html,
            "<path d=\"M{} {} C{} {} {} {} {} {}\"/>",
            x0 - ox, y0 - oy, c1x - ox, c1y - oy, c2x - ox, c2y - oy, x3 - ox, y3 - oy
        );
        if let Some(label) = label {
            let mid = |a: f32, b: f32, c: f32, d: f32| (a + 3.0 * b + 3.0 * c + d) / 8.0;
            let (mx, my) = (mid(x0, c1x, c2x, x3) - ox, mid(y0, c1y, c2y, y3) - oy);
            let _ = write!(html, "<foreignObject x={} y={} width=240 height=40><div class=label><span>{}</span></div></foreignObject>", mx - 120.0, my - 12.0, escape(label));
        }
    }
    html.push_str("</svg>");
    for node in graph.nodes.iter().filter(|n| n.kind != NodeKind::Group) {
        let mut style = place(node.rect);
        if let Some(hue) = node.color {
            let _ = write!(style, ";background:{}", pastel(hue));
        }
        if let NodeKind::Shape { form } = node.kind {
            let _ = write!(style, ";{}", outline(form));
            let fill = if node.color.is_some() { "" } else { ";background:#fff" };
            let _ = write!(html, "<div class=\"card shape\" style=\"{style}{fill}\"><div class=shape-text>{}</div></div>", escape(&node.title));
            continue;
        }
        let _ = write!(html, "<div class=\"card\" style=\"{style}\">");
        let picture = |path: &Path, class: &str| format!("<img class={class} src=\"{}\">", file_url(path));
        let title = format!("<div class=title>{}</div>", escape(&shown_title(node)));
        match &node.kind {
            NodeKind::Group | NodeKind::Shape { .. } => {}
            NodeKind::Note => {
                if let Some(cover) = &node.cover {
                    html.push_str(&picture(cover, "cover"));
                }
                html.push_str("<div class=text>");
                if !node.title.trim().is_empty() {
                    html.push_str(&title);
                }
                let _ = write!(html, "<div class=body>{}</div></div>", body_html(&node.body));
            }
            NodeKind::Link { url, shot } => {
                if let Shot::Ready { path, .. } = shot {
                    html.push_str(&picture(path, "shot"));
                }
                let _ = write!(html, "<div class=text>{title}<div class=body>{}</div><div class=meta>{}</div></div>", body_html(&node.body), escape(url));
            }
            NodeKind::Image { shot, .. } => {
                if let Shot::Ready { path, .. } = shot {
                    html.push_str(&picture(path, "image"));
                }
                if !node.title.trim().is_empty() {
                    let _ = write!(html, "<div class=caption>{}</div>", escape(&node.title));
                }
            }
            NodeKind::File { path, shot } => {
                if let Shot::Ready { path, .. } = shot {
                    html.push_str(&picture(path, "thumb"));
                }
                let ext = path.extension().map(|e| e.to_string_lossy().to_uppercase()).unwrap_or_default();
                let _ = write!(html, "<div class=text>{title}<div class=meta>{}</div></div>", escape(&ext));
            }
        }
        html.push_str("</div>");
    }
    html.push_str("</body>");
    Ok(html)
}

/// The curve the canvas draws between `a` and `b`, through their facing sides.
fn curve(a: Rect, b: Rect) -> ((f32, f32), (f32, f32), (f32, f32), (f32, f32)) {
    let ((fx, fy), (tx, ty)) = (a.center(), b.center());
    let (dx, dy) = (tx - fx, ty - fy);
    if dx.abs() >= dy.abs() {
        let s = dx.signum();
        let (p0, p3) = ((fx + s * a.w / 2.0, fy), (tx - s * b.w / 2.0, ty));
        let bend = ((p3.0 - p0.0).abs() / 2.0).max(40.0);
        (p0, (p0.0 + s * bend, p0.1), (p3.0 - s * bend, p3.1), p3)
    } else {
        let s = dy.signum();
        let (p0, p3) = ((fx, fy + s * a.h / 2.0), (tx, ty - s * b.h / 2.0));
        let bend = ((p3.1 - p0.1).abs() / 2.0).max(40.0);
        (p0, (p0.0, p0.1 + s * bend), (p3.0, p3.1 - s * bend), p3)
    }
}

const STYLE: &str = "\
*{box-sizing:border-box;margin:0}\
body{position:relative;background:#f4f4f2;font:13px/1.5 -apple-system,BlinkMacSystemFont,'Helvetica Neue',sans-serif;color:#2b2b2a;-webkit-print-color-adjust:exact;print-color-adjust:exact}\
svg{position:absolute;left:0;top:0;overflow:visible}\
path{fill:none;stroke:#a3a3a0;stroke-width:1.5}\
.label{display:flex;justify-content:center}.label span{background:#f4f4f2;padding:0 6px;font-size:12px;color:#6b6b68}\
.group{position:absolute;border-radius:16px;background:rgba(0,0,0,.035)}\
.group-title{padding:16px 24px;font-size:15px;font-weight:600;color:#5c5c59}\
.card{position:absolute;display:flex;flex-direction:column;overflow:hidden;border-radius:12px;background:#fff;box-shadow:0 1px 2px rgba(0,0,0,.06),0 4px 16px rgba(0,0,0,.06)}\
.cover,.shot,.image,.thumb{display:block;width:100%;flex:none;object-fit:cover;object-position:top}\
.image{flex:1;min-height:0;object-fit:contain}.thumb{max-height:60%;object-fit:contain;background:#ededeb;padding:8px}\
.shot{max-height:65%}\
.shape{align-items:center;justify-content:center;padding:12px 24px;text-align:center;font-size:15px;font-weight:600;box-shadow:none;border:1px solid rgba(0,0,0,.08)}\
.shape-text{overflow:hidden;overflow-wrap:anywhere}\
.text{padding:14px 16px;min-height:0;overflow:hidden}\
.title{font-size:15px;font-weight:600;line-height:1.4;margin-bottom:4px}\
.body p,.body ul,.body ol,.body pre,.body blockquote,.body table{margin:0 0 8px}\
.body h1,.body h2,.body h3{font-size:14px;margin:8px 0 4px}\
.body ul,.body ol{padding-left:20px}.body li:has(>input){list-style:none;margin-left:-20px}\
.body img{max-width:100%;border-radius:6px}\
.body pre{background:#f1f1ef;border-radius:6px;padding:8px;white-space:pre-wrap;font:12px/1.5 ui-monospace,Menlo,monospace}\
.body code{font:12px ui-monospace,Menlo,monospace}\
.body a{color:#a3289c;text-decoration:none}\
.meta{margin-top:6px;font-size:12px;color:#8a8a87;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}\
.caption{padding:8px 16px;font-size:13px;color:#5c5c59}\
@media print{.card{box-shadow:none;border:1px solid #e2e2df}}";

/// Draws `graph` into `out` as a PNG or a one-page PDF the size of the
/// cards, through headless Chrome.
pub fn to_picture(graph: &Graph, out: &Path, kind: Picture) -> Result<()> {
    let view = extent(graph).context("there is nothing to draw")?;
    let work = tempdir_for(out)?;
    let page = work.join("board.html");
    std::fs::write(&page, to_html(graph)?)?;
    let (w, h) = (view.w.ceil() as u32, view.h.ceil() as u32);
    let scale = (MAX_PIXELS / view.w.max(view.h)).min(2.0);
    let made = work.join(match kind {
        Picture::Png => "board.png",
        Picture::Pdf => "board.pdf",
    });
    let mut chrome = command(chrome()?);
    chrome
        .args(["--headless=new", "--disable-gpu", "--hide-scrollbars", "--no-first-run", "--no-default-browser-check", "--allow-file-access-from-files"])
        .arg(format!("--user-data-dir={}", work.join("profile").display()))
        .arg(format!("--window-size={w},{h}"))
        .arg(format!("--force-device-scale-factor={scale}"));
    match kind {
        Picture::Png => chrome.arg(format!("--screenshot={}", made.display())),
        Picture::Pdf => chrome.arg("--no-pdf-header-footer").arg(format!("--print-to-pdf={}", made.display())),
    };
    let output = chrome.arg(file_url(&page)).output();
    let result = match output {
        Ok(_) if made.exists() => std::fs::copy(&made, out).map(|_| ()).map_err(anyhow::Error::from),
        Ok(output) => Err(anyhow::anyhow!("Chrome drew nothing ({})", output.status)),
        Err(e) => Err(e.into()),
    };
    let _ = std::fs::remove_dir_all(&work);
    result
}

/// A fresh folder for Chrome's work, named after `out` so two exports never share one.
fn tempdir_for(out: &Path) -> Result<PathBuf> {
    let stem = out.file_stem().unwrap_or_default().to_string_lossy();
    let dir = std::env::temp_dir().join(format!("brain-export-{}-{}", file_name(&stem, "board"), std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BoardId, Origin};

    fn node(id: &str, kind: NodeKind, title: &str, body: &str, rect: Rect) -> Node {
        Node {
            id: NodeId(id.into()),
            board: BoardId("b".into()),
            kind,
            title: title.into(),
            body: body.into(),
            rect,
            created_at: 0,
            updated_at: 0,
            cover: None,
            origin: Origin::User,
            content: None,
            pdf: false,
            color: None,
        }
    }

    fn at(x: f32, y: f32) -> Rect {
        Rect { x, y, w: 280.0, h: 180.0 }
    }

    fn edge(from: &str, to: &str, label: Option<&str>, mention: bool) -> Edge {
        Edge { from: NodeId(from.into()), to: NodeId(to.into()), label: label.map(Into::into), mention }
    }

    #[test]
    fn a_chosen_group_brings_what_it_frames_and_only_inner_edges_come() {
        let graph = Graph {
            nodes: vec![
                node("g", NodeKind::Group, "Frame", "", Rect { x: -24.0, y: -56.0, w: 700.0, h: 300.0 }),
                node("a", NodeKind::Note, "A", "", at(0.0, 0.0)),
                node("b", NodeKind::Note, "B", "", at(320.0, 0.0)),
                node("out", NodeKind::Note, "Out", "", at(0.0, 600.0)),
            ],
            edges: vec![edge("a", "b", None, false), edge("b", "out", None, false)],
        };
        let part = scope(&graph, &[NodeId("g".into())]);
        let ids: Vec<&str> = part.nodes.iter().map(|n| n.id.0.as_str()).collect();
        assert_eq!(ids, ["g", "a", "b"]);
        assert_eq!(part.edges, [edge("a", "b", None, false)]);
        assert_eq!(scope(&graph, &[]).nodes.len(), 4, "nothing chosen is the whole board");
    }

    #[test]
    fn a_board_becomes_markdown_pages_attachments_and_a_canvas() {
        let dir = tempfile::tempdir().unwrap();
        let picture = dir.path().join("01-cover.png");
        std::fs::write(&picture, crate::test_support::png(2, 1)).unwrap();
        let mut plan = node("a", NodeKind::Note, "Plan: v2", &format!("See [[Ideas]].\n\n![](<{}>)", picture.display()), at(0.0, 0.0));
        plan.cover = Some(picture.clone());
        let graph = Graph {
            nodes: vec![
                plan,
                node("b", NodeKind::Note, "Ideas", "- [ ] one", at(400.0, 0.0)),
                node("c", NodeKind::Note, "ideas", "", at(800.0, 0.0)),
                node("l", NodeKind::Link { url: "https://example.com/x".into(), shot: Shot::NoPicture }, "Example", "worth a read", at(0.0, 400.0)),
                node("g", NodeKind::Group, "Frame", "", Rect { x: -24.0, y: -56.0, w: 1200.0, h: 300.0 }),
            ],
            edges: vec![edge("a", "b", None, true), edge("a", "l", Some("source"), false)],
        };
        let folder = to_markdown(&graph, "My/Board", dir.path()).unwrap();
        assert_eq!(folder, dir.path().join("My-Board"));
        let read = |name: &str| std::fs::read_to_string(folder.join(name)).unwrap();

        assert_eq!(
            read("Plan- v2.md"),
            "![](attachments/01-cover.png)\n\nSee [[Ideas]].\n\n![](attachments/01-cover.png)\n\n## Connections\n\n- [[Example]] source\n"
        );
        assert_eq!(read("Ideas.md"), "- [ ] one\n");
        assert!(folder.join("ideas 2.md").exists(), "names differ in more than case");
        assert_eq!(read("Example.md"), "---\nurl: https://example.com/x\n---\n\n[Example](<https://example.com/x>)\n\nworth a read\n");
        assert!(folder.join("attachments/01-cover.png").exists());

        let canvas: serde_json::Value = serde_json::from_str(&read("My-Board.canvas")).unwrap();
        assert_eq!(canvas["nodes"][0], json!({"id": "a", "type": "file", "file": "Plan- v2.md", "x": 0.0, "y": 0.0, "width": 280.0, "height": 180.0}));
        assert_eq!(canvas["nodes"][4]["type"], "group");
        assert_eq!(canvas["nodes"][4]["label"], "Frame");
        assert_eq!(canvas["edges"][1], json!({"id": "a-l", "fromNode": "a", "toNode": "l", "fromSide": "bottom", "toSide": "top", "label": "source"}));

        assert_eq!(to_markdown(&graph, "My/Board", dir.path()).unwrap(), dir.path().join("My-Board 2"), "an export never writes over another");
    }

    #[test]
    fn a_link_to_a_renamed_file_keeps_its_words() {
        let graph = Graph {
            nodes: vec![node("a", NodeKind::Note, "A", "go to [[Q?]]", at(0.0, 0.0)), node("q", NodeKind::Note, "Q?", "", at(400.0, 0.0))],
            edges: vec![],
        };
        let dir = tempfile::tempdir().unwrap();
        let folder = to_markdown(&graph, "B", dir.path()).unwrap();
        assert_eq!(std::fs::read_to_string(folder.join("A.md")).unwrap(), "go to [[Q-|Q?]]\n");
    }

    #[test]
    fn the_page_draws_every_card_where_it_is_and_escapes_text() {
        let graph = Graph {
            nodes: vec![
                node("a", NodeKind::Note, "<b>Plan</b>", "**bold**", at(100.0, 100.0)),
                node("b", NodeKind::Note, "B", "", at(500.0, 100.0)),
            ],
            edges: vec![edge("a", "b", Some("then"), false)],
        };
        let html = to_html(&graph).unwrap();
        assert!(html.contains("left:48px;top:48px;width:280px;height:180px"), "the first card sits one margin in");
        assert!(html.contains("&lt;b&gt;Plan&lt;/b&gt;"));
        assert!(html.contains("<strong>bold</strong>"));
        let linked = to_html(&Graph { nodes: vec![node("c", NodeKind::Note, "", "see [[B|the next]]", at(0.0, 0.0))], edges: vec![] }).unwrap();
        assert!(linked.contains("see <a href=\"#\">the next</a>"), "a link reads as its words");
        assert!(html.contains("<path d=\"M328 138 C388 138 388 138 448 138\"/>"));
        assert!(html.contains(">then</span>"));
        assert!(to_html(&Graph::default()).is_err());
    }

    #[test]
    #[ignore = "needs Chrome"]
    fn chrome_draws_a_png_and_a_pdf() {
        let graph = Graph { nodes: vec![node("a", NodeKind::Note, "Plan", "- one\n- two", at(0.0, 0.0))], edges: vec![] };
        let dir = tempfile::tempdir().unwrap();
        let png = dir.path().join("b.png");
        to_picture(&graph, &png, Picture::Png).unwrap();
        assert_eq!(crate::image_size(&png), Some((752.0, 552.0)), "the cards and their margin at twice the size");
        let pdf = dir.path().join("b.pdf");
        to_picture(&graph, &pdf, Picture::Pdf).unwrap();
        assert!(std::fs::read(&pdf).unwrap().starts_with(b"%PDF"));
    }

    #[test]
    fn a_shape_is_a_canvas_text_and_a_color_is_obsidians_number() {
        let mut shape = node("s", NodeKind::Shape { form: Form::Diamond }, "Ship it?", "", Rect { x: 10.0, y: 20.0, w: 160.0, h: 96.0 });
        shape.color = Some(Hue::Pink);
        let mut note = node("n", NodeKind::Note, "N", "", at(400.0, 0.0));
        note.color = Some(Hue::Purple);
        let graph = Graph { nodes: vec![shape, note, node("p", NodeKind::Note, "Plain", "", at(800.0, 0.0))], edges: vec![edge("n", "s", None, false)] };
        let dir = tempfile::tempdir().unwrap();
        let folder = to_markdown(&graph, "B", dir.path()).unwrap();

        let canvas: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(folder.join("B.canvas")).unwrap()).unwrap();
        assert_eq!(canvas["nodes"][0], json!({"id": "s", "type": "text", "text": "Ship it?", "color": "1", "x": 10.0, "y": 20.0, "width": 160.0, "height": 96.0}));
        assert_eq!(canvas["nodes"][1]["color"], "6");
        assert_eq!(canvas["nodes"][2].get("color"), None);
        assert!(!folder.join("Shape.md").exists(), "a shape has no page");
    }

    #[test]
    fn a_shape_is_drawn_as_a_filled_outline_with_its_title_inside() {
        let mut shape = node("s", NodeKind::Shape { form: Form::Ellipse }, "A <b>", "", at(0.0, 0.0));
        shape.color = Some(Hue::Green);
        let html = to_html(&Graph { nodes: vec![shape], edges: vec![] }).unwrap();
        assert!(html.contains("<div class=\"card shape\" style=\"left:48px;top:48px;width:280px;height:180px;background:#d1eecf;border-radius:50%\"><div class=shape-text>A &lt;b&gt;</div></div>"), "{html}");
    }
}
