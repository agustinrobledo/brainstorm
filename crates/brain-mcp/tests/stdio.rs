use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

struct Session {
    child: Child,
    stdin: ChildStdin,
    out: BufReader<ChildStdout>,
    next_id: u64,
}

impl Session {
    fn start(home: &std::path::Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_brain-mcp"))
            .env("BRAIN_HOME", home)
            .env("BRAIN_CHROME", "/nonexistent")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take().unwrap();
        let out = BufReader::new(child.stdout.take().unwrap());
        Self { child, stdin, out, next_id: 1 }
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        writeln!(self.stdin, "{}", json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})).unwrap();
        let mut line = String::new();
        self.out.read_line(&mut line).unwrap();
        let reply: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(reply["id"], id);
        reply
    }

    fn call(&mut self, tool: &str, args: Value) -> Value {
        let r = self.request("tools/call", json!({"name": tool, "arguments": args}));
        assert_eq!(r["result"]["isError"], false, "{r}");
        serde_json::from_str(r["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

#[test]
fn full_session() {
    let home = tempfile::tempdir().unwrap();
    let mut s = Session::start(home.path());

    let init = s.request("initialize", json!({"protocolVersion": "2025-06-18", "capabilities": {}}));
    assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(init["result"]["serverInfo"]["name"], "brainstorm");
    assert!(init["result"]["capabilities"]["tools"].is_object());
    writeln!(s.stdin, "{}", json!({"jsonrpc": "2.0", "method": "notifications/initialized"})).unwrap();

    let list = s.request("tools/list", json!({}));
    let names: Vec<&str> = list["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(
        names,
        [
            "search", "get_node", "get_neighborhood", "list_nodes", "list_boards", "create_board", "create_note", "create_shape", "add_link", "add_image", "add_file", "create_group", "update_node", "set_cover",
            "connect", "disconnect", "delete_node"
        ]
    );

    let a = s.call("create_note", json!({"title": "Ownership", "body": "Each value has one owner."}));
    assert_eq!(a["title"], "Ownership");
    assert_eq!(a["kind"], "note");
    let a_id = a["id"].as_str().unwrap().to_owned();

    let b = s.call(
        "create_note",
        json!({"title": "Borrowing", "body": "References borrow without owning.", "connect_to": [{"id": a_id, "label": "builds on"}], "near": a_id}),
    );
    let b_id = b["id"].as_str().unwrap().to_owned();

    let hits = s.call("search", json!({"query": "borrow"}));
    assert_eq!(hits.as_array().unwrap().len(), 1);
    assert_eq!(hits[0]["title"], "Borrowing");
    assert_eq!(hits[0]["board"], "Brainstorm");
    let hits = s.call("search", json!({"query": "owning"}));
    assert_eq!(hits[0]["snippet"], "References borrow without **owning**.");

    let got = s.call("get_node", json!({"id": a_id}));
    assert_eq!(got["body"], "Each value has one owner.");
    assert_eq!(got["neighbors"], json!([{"id": b_id, "title": "Borrowing", "label": "builds on", "direction": "in"}]));

    s.call("update_node", json!({"id": a_id, "append": "Moves transfer ownership."}));
    let got = s.call("get_node", json!({"id": a_id}));
    assert_eq!(got["body"], "Each value has one owner.\n\nMoves transfer ownership.");

    let link = s.call("add_link", json!({"url": "example.com", "note": "reference", "connect_to": [{"id": a_id}]}));
    assert_eq!(link["kind"], "link");
    assert_eq!(link["source"], "https://example.com");

    let map = s.call("list_nodes", json!({}));
    assert_eq!(map["nodes"].as_array().unwrap().len(), 3);
    assert_eq!(map["edges"].as_array().unwrap().len(), 2);

    s.call("delete_node", json!({"id": b_id}));
    assert_eq!(s.call("list_nodes", json!({}))["edges"].as_array().unwrap().len(), 1);

    let bad = s.request("tools/call", json!({"name": "get_node", "arguments": {"id": "nope"}}));
    assert_eq!(bad["result"]["isError"], true);
    assert!(bad["result"]["content"][0]["text"].as_str().unwrap().contains("not found"));

    let unknown = s.request("nope/method", json!({}));
    assert_eq!(unknown["error"]["code"], -32601);
}

#[test]
fn everything_the_create_tools_make_is_claudes() {
    let home = tempfile::tempdir().unwrap();
    let mut s = Session::start(home.path());
    let note = s.call("create_note", json!({"title": "Ownership", "body": "One owner."}));
    let link = s.call("add_link", json!({"url": "example.com"}));
    let group = s.call("create_group", json!({"title": "Rust", "node_ids": [note["id"]]}));

    let store = brain_core::Store::open(home.path()).unwrap();
    for made in [&note, &link, &group] {
        let id = brain_core::NodeId(made["id"].as_str().unwrap().to_owned());
        assert_eq!(store.node(&id).unwrap().unwrap().origin, brain_core::Origin::Claude, "{made}");
    }
}

fn summaries(home: &std::path::Path) -> Vec<String> {
    let store = brain_core::Store::open(home).unwrap();
    store.activity_after(0).unwrap().into_iter().map(|a| a.summary).collect()
}

#[test]
fn each_write_logs_one_activity_and_reads_log_none() {
    let home = tempfile::tempdir().unwrap();
    let mut s = Session::start(home.path());

    let a = s.call("create_note", json!({"title": "Ownership", "body": "One owner."}));
    assert_eq!(summaries(home.path()), ["Created “Ownership”"]);

    s.call("update_node", json!({"id": a["id"], "title": "Owning"}));
    assert_eq!(summaries(home.path()), ["Created “Ownership”", "Edited “Owning”"]);

    s.call("get_node", json!({"id": a["id"]}));
    s.call("list_nodes", json!({}));
    s.call("search", json!({"query": "own"}));
    s.call("list_boards", json!({}));
    s.call("create_board", json!({"name": "Research"}));
    let missing = s.request("tools/call", json!({"name": "update_node", "arguments": {"id": "nope", "title": "x"}}));
    assert_eq!(missing["result"]["isError"], true);
    assert_eq!(summaries(home.path()).len(), 2, "reads, a new board and a failed write log nothing");

    s.call("delete_node", json!({"id": a["id"]}));
    assert_eq!(summaries(home.path()), ["Created “Ownership”", "Edited “Owning”", "Deleted “Owning”"]);
}

#[test]
fn every_write_tool_says_what_it_did() {
    let home = tempfile::tempdir().unwrap();
    let mut s = Session::start(home.path());
    let picture = home.path().join("cover.png");
    std::fs::write(&picture, png(4, 2)).unwrap();

    let a = s.call("create_note", json!({"title": "A", "body": ""}));
    let b = s.call("create_note", json!({"title": "B", "body": ""}));
    s.call("add_link", json!({"url": "example.com", "title": "Example"}));
    s.call("add_image", json!({"path": picture}));
    s.call("add_file", json!({"path": picture}));
    s.call("create_group", json!({"title": "Letters", "node_ids": [a["id"], b["id"]]}));
    s.call("set_cover", json!({"id": a["id"], "path": picture}));
    s.call("set_cover", json!({"id": a["id"]}));
    s.call("connect", json!({"from": a["id"], "to": b["id"]}));
    s.call("disconnect", json!({"from": a["id"], "to": b["id"]}));
    s.call("disconnect", json!({"from": a["id"], "to": b["id"]}));

    assert_eq!(
        summaries(home.path()),
        [
            "Created “A”",
            "Created “B”",
            "Added link “Example”",
            "Added image",
            "Added file “cover.png”",
            "Grouped 2 notes in “Letters”",
            "Set the cover of “A”",
            "Removed the cover of “A”",
            "Connected “A” to “B”",
            "Disconnected “A” from “B”",
        ],
        "the second disconnect changed nothing"
    );
}

#[test]
fn restoring_the_before_of_a_create_removes_the_node_and_its_edges() {
    let home = tempfile::tempdir().unwrap();
    let mut s = Session::start(home.path());
    let a = s.call("create_note", json!({"title": "A", "body": ""}));
    s.call("create_note", json!({"title": "B", "body": "", "connect_to": [{"id": a["id"], "label": "extends"}]}));

    let store = brain_core::Store::open(home.path()).unwrap();
    let created = store.activity_after(0).unwrap().pop().unwrap();
    assert_eq!(created.summary, "Created “B”");
    assert_eq!(created.board, *store.board());
    assert_eq!(store.graph().unwrap().edges.len(), 1);

    store.restore(&created.before).unwrap();
    let g = store.graph().unwrap();
    assert_eq!(g.nodes.iter().map(|n| n.title.as_str()).collect::<Vec<_>>(), ["A"]);
    assert_eq!(g.edges, vec![]);

    store.restore(&created.after).unwrap();
    let g = store.graph().unwrap();
    assert_eq!(g.nodes.iter().map(|n| n.title.as_str()).collect::<Vec<_>>(), ["A", "B"]);
    assert_eq!(g.edges[0].label.as_deref(), Some("extends"));
}

#[test]
fn boards_scope_new_nodes_and_list_nodes() {
    let home = tempfile::tempdir().unwrap();
    let mut s = Session::start(home.path());

    let home_note = s.call("create_note", json!({"title": "On the open board", "body": ""}));
    assert_eq!(home_note["board"], "Brainstorm");

    let research = s.call("create_board", json!({"name": "Research"}));
    assert_eq!(research["name"], "Research");
    let dup = s.request("tools/call", json!({"name": "create_board", "arguments": {"name": "research"}}));
    assert_eq!(dup["result"]["isError"], true);

    let paper = s.call("create_note", json!({"title": "Paper", "body": "", "board": "research"}));
    assert_eq!(paper["board"], "Research");
    let paper_id = paper["id"].as_str().unwrap().to_owned();
    let follow = s.call("create_note", json!({"title": "Follow-up", "body": "", "near": paper_id}));
    assert_eq!(follow["board"], "Research");

    let open = s.call("list_nodes", json!({}));
    assert_eq!(open["board"], "Brainstorm");
    let titles = |map: &Value| map["nodes"].as_array().unwrap().iter().map(|n| n["title"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
    assert_eq!(titles(&open), ["On the open board"]);
    let other = s.call("list_nodes", json!({"board": research["id"]}));
    assert_eq!(titles(&other), ["Paper", "Follow-up"]);

    let boards = s.call("list_boards", json!({}));
    assert_eq!(
        boards.as_array().unwrap().iter().map(|b| (b["name"].as_str().unwrap(), b["nodes"].as_u64().unwrap(), b["active"].as_bool().unwrap())).collect::<Vec<_>>(),
        [("Brainstorm", 1, true), ("Research", 2, false)]
    );

    let hits = s.call("search", json!({"query": "paper"}));
    assert_eq!(hits[0]["board"], "Research");
    assert_eq!(s.call("get_node", json!({"id": paper_id}))["neighbors"], json!([]));

    let home_id = home_note["id"].as_str().unwrap();
    let cross = s.request("tools/call", json!({"name": "create_note", "arguments": {"title": "x", "body": "", "board": "Research", "connect_to": [{"id": home_id}]}}));
    assert_eq!(cross["result"]["isError"], true);
    let missing = s.request("tools/call", json!({"name": "list_nodes", "arguments": {"board": "nope"}}));
    assert!(missing["result"]["content"][0]["text"].as_str().unwrap().contains("not found"));

    let mut store = brain_core::Store::open(home.path()).unwrap();
    store.set_active_board(&brain_core::BoardId(research["id"].as_str().unwrap().to_owned())).unwrap();
    assert_eq!(s.call("create_note", json!({"title": "Now here", "body": ""}))["board"], "Research");
}

#[test]
fn a_title_in_double_brackets_becomes_a_mention_edge() {
    let home = tempfile::tempdir().unwrap();
    let mut s = Session::start(home.path());
    let target = s.call("create_note", json!({"title": "Ownership", "body": ""}))["id"].as_str().unwrap().to_owned();
    let source = s.call("create_note", json!({"title": "Borrowing", "body": "Builds on [[Ownership]]."}))["id"].as_str().unwrap().to_owned();

    let got = s.call("get_node", json!({"id": target}));
    assert_eq!(got["neighbors"], json!([{"id": source, "title": "Borrowing", "label": null, "direction": "in", "via": "mention"}]));
    assert_eq!(s.call("list_nodes", json!({}))["edges"], json!([{"from": source, "to": target, "label": null, "via": "mention"}]));

    s.call("update_node", json!({"id": source, "body": "No links now."}));
    assert_eq!(s.call("get_node", json!({"id": target}))["neighbors"], json!([]));

    let later = s.call("create_note", json!({"title": "Lifetimes", "body": ""}))["id"].as_str().unwrap().to_owned();
    s.call("update_node", json!({"id": source, "append": "See [[lifetimes]]."}));
    let got = s.call("get_node", json!({"id": source}));
    assert_eq!(got["neighbors"], json!([{"id": later, "title": "Lifetimes", "label": null, "direction": "out", "via": "mention"}]));
}

const HUB_RIGHT: f32 = 320.0;

#[test]
fn notes_created_near_one_node_get_separate_spots() {
    let home = tempfile::tempdir().unwrap();
    let mut s = Session::start(home.path());
    let hub = s.call("create_note", json!({"title": "Hub", "body": ""}))["id"].as_str().unwrap().to_owned();
    for i in 0..3 {
        s.call("create_note", json!({"title": format!("Spoke {i}"), "body": "", "near": hub}));
    }

    let store = brain_core::Store::open(home.path()).unwrap();
    let rects: Vec<brain_core::Rect> = store.graph().unwrap().nodes.iter().map(|n| n.rect).collect();
    assert_eq!(rects.len(), 4);
    for (i, a) in rects.iter().enumerate() {
        for b in &rects[i + 1..] {
            let apart = a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y;
            assert!(apart, "{a:?} overlaps {b:?}");
        }
    }
    let spokes: Vec<(f32, f32)> = rects[1..].iter().map(|r| (r.x, r.y)).collect();
    assert_eq!(spokes, [(HUB_RIGHT, rects[0].y), (HUB_RIGHT, rects[0].y + 220.0), (HUB_RIGHT, rects[0].y - 220.0)]);
}

/// A valid grayscale PNG of `w` x `h` black pixels.
fn png(w: u32, h: u32) -> Vec<u8> {
    fn crc(bytes: &[u8]) -> u32 {
        let mut c = !0u32;
        for &b in bytes {
            c ^= b as u32;
            for _ in 0..8 {
                c = if c & 1 == 1 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 };
            }
        }
        !c
    }
    fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        out.extend((data.len() as u32).to_be_bytes());
        let body: Vec<u8> = kind.iter().chain(data).copied().collect();
        out.extend(&body);
        out.extend(crc(&body).to_be_bytes());
    }
    let mut header = Vec::new();
    header.extend(w.to_be_bytes());
    header.extend(h.to_be_bytes());
    header.extend([8, 0, 0, 0, 0]);
    let raw: Vec<u8> = (0..h).flat_map(|_| std::iter::once(0).chain((0..w).map(|_| 0))).collect();
    let (mut a, mut b) = (1u32, 0u32);
    for &x in &raw {
        a = (a + x as u32) % 65521;
        b = (b + a) % 65521;
    }
    let mut z = vec![0x78, 0x01, 0x01];
    z.extend((raw.len() as u16).to_le_bytes());
    z.extend((!(raw.len() as u16)).to_le_bytes());
    z.extend(&raw);
    z.extend(((b << 16) | a).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    chunk(&mut out, b"IHDR", &header);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}

#[test]
fn images_files_and_groups() {
    let home = tempfile::tempdir().unwrap();
    let files = tempfile::tempdir().unwrap();
    let png_path = files.path().join("diagram.png");
    std::fs::write(&png_path, png(40, 20)).unwrap();
    let doc_path = files.path().join("notes.txt");
    std::fs::write(&doc_path, "hello").unwrap();
    let mut s = Session::start(home.path());

    let img = s.call("add_image", json!({"path": png_path, "title": "Diagram"}));
    assert_eq!(img["kind"], "image");
    assert_eq!(img["title"], "Diagram");
    assert_eq!(img["source"], Value::Null);
    assert_eq!(img["preview"], "ready");

    let remote = s.call("add_image", json!({"url": "http://127.0.0.1:1/pic.png"}));
    assert_eq!(remote["kind"], "image");
    assert_eq!(remote["source"], "http://127.0.0.1:1/pic.png");
    assert_eq!(remote["preview"], "pending");

    for args in [json!({}), json!({"url": "example.com/a.png", "path": png_path})] {
        let r = s.request("tools/call", json!({"name": "add_image", "arguments": args}));
        assert_eq!(r["result"]["isError"], true);
        assert!(r["result"]["content"][0]["text"].as_str().unwrap().contains("exactly one of url or path"));
    }

    let file = s.call("add_file", json!({"path": doc_path}));
    assert_eq!(file["kind"], "file");
    assert_eq!(file["title"], "notes.txt");
    assert_eq!(file["source"], doc_path.to_string_lossy().as_ref());
    assert_eq!(file["preview"], "pending");
    assert!(file.get("missing").is_none());
    std::fs::remove_file(&doc_path).unwrap();
    assert_eq!(s.call("get_node", json!({"id": file["id"]}))["missing"], true, "a file gone from disk says so");

    let a = s.call("create_note", json!({"title": "A", "body": ""}))["id"].as_str().unwrap().to_owned();
    let b = s.call("create_note", json!({"title": "B", "body": "", "near": a}))["id"].as_str().unwrap().to_owned();
    let group = s.call("create_group", json!({"title": "Pair", "node_ids": [a, b]}));
    assert_eq!(group["kind"], "group");
    assert_eq!(group["title"], "Pair");
    assert_eq!(group["children"], json!([a, b]));
    let group_id = group["id"].as_str().unwrap();

    let got = s.call("get_node", json!({"id": group_id}));
    assert_eq!(got["children"], json!([a, b]));
    assert!(got.get("preview").is_none());

    let empty = s.request("tools/call", json!({"name": "create_group", "arguments": {"title": "x", "node_ids": []}}));
    assert_eq!(empty["result"]["isError"], true);
    let unknown = s.request("tools/call", json!({"name": "create_group", "arguments": {"title": "x", "node_ids": ["nope"]}}));
    assert!(unknown["result"]["content"][0]["text"].as_str().unwrap().contains("not found"));
}

#[test]
fn get_neighborhood_walks_edges_and_groups_out_to_depth() {
    let home = tempfile::tempdir().unwrap();
    let mut s = Session::start(home.path());
    let note = |s: &mut Session, title: &str, near: Option<&str>| {
        s.call("create_note", json!({"title": title, "body": format!("about {title}"), "near": near}))["id"].as_str().unwrap().to_owned()
    };
    let a = note(&mut s, "a", None);
    let b = note(&mut s, "b", Some(&a));
    let c = note(&mut s, "c", Some(&b));
    let d = note(&mut s, "d", Some(&c));
    for (from, to) in [(&a, &b), (&b, &c), (&c, &d)] {
        s.call("connect", json!({"from": from, "to": to}));
    }
    let group = s.call("create_group", json!({"title": "frame", "node_ids": [a]}))["id"].as_str().unwrap().to_owned();
    s.call("create_note", json!({"title": "unrelated", "body": ""}));

    let titles = |r: &Value| r["nodes"].as_array().unwrap().iter().map(|n| (n["title"].as_str().unwrap().to_owned(), n["distance"].as_u64().unwrap())).collect::<Vec<_>>();
    let pairs = |r: &Value| r["edges"].as_array().unwrap().iter().map(|e| (e["from"].as_str().unwrap().to_owned(), e["to"].as_str().unwrap().to_owned())).collect::<Vec<_>>();
    let t = |s: &str, d: u64| (s.to_owned(), d);

    let one = s.call("get_neighborhood", json!({"node": b, "depth": 1}));
    assert_eq!(one["center"], b);
    assert_eq!(one["board"], "Brainstorm");
    assert_eq!(one["truncated"], false);
    assert_eq!(titles(&one), [t("b", 0), t("a", 1), t("c", 1)]);
    assert_eq!(one["nodes"][0]["preview"], "about b");
    assert_eq!(one["nodes"][0]["kind"], "note");
    assert_eq!(pairs(&one), [(a.clone(), b.clone()), (b.clone(), c.clone())]);

    let two = s.call("get_neighborhood", json!({"node": b}));
    assert_eq!(titles(&two), [t("b", 0), t("a", 1), t("c", 1), t("frame", 2), t("d", 2)]);
    assert_eq!(pairs(&two), [(a.clone(), b.clone()), (b.clone(), c.clone()), (c.clone(), d.clone())]);

    let from_a = s.call("get_neighborhood", json!({"node": a, "depth": 1}));
    assert_eq!(titles(&from_a), [t("a", 0), t("b", 1), t("frame", 1)]);
    assert_eq!(from_a["nodes"][2]["id"], group);
    assert_eq!(from_a["nodes"][2]["kind"], "group");
    assert_eq!(from_a["nodes"][2]["via"], "group");
    assert!(from_a["nodes"][1].get("via").is_none());

    let from_group = s.call("get_neighborhood", json!({"node": group, "depth": 1}));
    assert_eq!(titles(&from_group), [t("frame", 0), t("a", 1)]);
    assert_eq!(from_group["nodes"][1]["via"], "group");

    let all = s.call("get_neighborhood", json!({"node": b, "depth": 9}));
    assert_eq!(titles(&all), [t("b", 0), t("a", 1), t("c", 1), t("frame", 2), t("d", 2)]);
    assert!(!titles(&all).iter().any(|(title, _)| title == "unrelated"));
}

#[test]
fn get_node_reads_the_text_of_a_link_cut_at_20000_characters_and_search_finds_it() {
    let home = tempfile::tempdir().unwrap();
    let store = brain_core::Store::open(home.path()).unwrap();
    let link = store.create_link("https://example.com/post", Some("Post"), "my note", None).unwrap();
    store.claim_capture().unwrap();
    let text = format!("Zebras graze at dusk. {}", "x".repeat(25_000));
    store.finish_capture(&link.id, Ok(None), None, Some(&text)).unwrap();
    let short = store.create_link("https://example.com/short", Some("Short"), "", None).unwrap();
    store.claim_capture().unwrap();
    store.finish_capture(&short.id, Ok(None), None, Some("All of it")).unwrap();
    let note = store.create_note("Plain", "", None).unwrap();
    let mut s = Session::start(home.path());

    let got = s.call("get_node", json!({"id": link.id}));
    assert_eq!(got["preview"], "no_picture");
    assert_eq!(got["body"], "my note");
    assert_eq!(got["content"], text[..20_000]);
    assert_eq!(got["content_truncated"], true);

    let got = s.call("get_node", json!({"id": short.id}));
    assert_eq!(got["content"], "All of it");
    assert!(got.get("content_truncated").is_none());
    assert!(s.call("get_node", json!({"id": note.id})).get("content").is_none());

    let hits = s.call("search", json!({"query": "zebras"}));
    assert_eq!(hits[0]["id"], link.id.0);
    assert!(hits[0]["snippet"].as_str().unwrap().starts_with("**Zebras** graze"), "{hits}");
}

#[test]
fn inbox_puts_a_node_in_the_inbox_whatever_board_or_near_says() {
    let home = tempfile::tempdir().unwrap();
    let mut s = Session::start(home.path());
    let open = s.call("create_note", json!({"title": "On the board", "body": ""}));

    let loose = s.call("create_note", json!({"title": "Sort me", "body": "", "inbox": true, "board": "Brainstorm", "near": open["id"]}));
    assert_eq!(loose["board"], "Inbox");
    let link = s.call("add_link", json!({"url": "example.com", "inbox": true}));
    assert_eq!(link["board"], "Inbox");

    let store = brain_core::Store::open(home.path()).unwrap();
    assert_eq!(store.inbox().unwrap().iter().map(|n| n.title.as_str()).collect::<Vec<_>>(), ["example.com", "Sort me"]);
    assert_eq!(store.graph().unwrap().nodes.len(), 1, "the open board only has its own note");
    assert_eq!(summaries(home.path()), ["Created “On the board”", "Created “Sort me”", "Added link “example.com”"]);
    let logged = store.activity_after(0).unwrap();
    assert_eq!(logged[1].board, brain_core::BoardId::inbox());

    assert_eq!(s.call("search", json!({"query": "sort"}))[0]["board"], "Inbox");
    let boards = s.call("list_boards", json!({}));
    assert_eq!(boards.as_array().unwrap().len(), 1, "the inbox is not a board");
    let after = s.call("create_note", json!({"title": "Back on the board", "body": ""}));
    assert_eq!(after["board"], "Brainstorm", "the next call follows the open board again");
}

#[test]
fn shapes_and_colors_are_made_and_changed_through_the_tools() {
    let home = tempfile::tempdir().unwrap();
    let mut s = Session::start(home.path());

    let shape = s.call("create_shape", json!({"form": "diamond", "title": "Ship it?", "color": "orange", "x": 10, "y": 20, "w": 200}));
    assert_eq!((shape["kind"].as_str(), shape["form"].as_str(), shape["color"].as_str(), shape["title"].as_str()), (Some("shape"), Some("diamond"), Some("orange"), Some("Ship it?")));
    let id = shape["id"].as_str().unwrap().to_owned();

    let note = s.call("create_note", json!({"title": "N", "body": "", "color": "pink"}));
    assert_eq!(note["color"], "pink");
    assert_eq!(s.call("create_note", json!({"title": "Plain", "body": ""}))["color"], "auto");

    let changed = s.call("update_node", json!({"id": id, "form": "ellipse", "color": "auto", "title": "Done"}));
    assert_eq!((changed["form"].as_str(), changed["color"].as_str(), changed["title"].as_str()), (Some("ellipse"), Some("auto"), Some("Done")));

    let fail = |s: &mut Session, tool: &str, args: Value| {
        let r = s.request("tools/call", json!({"name": tool, "arguments": args}));
        assert_eq!(r["result"]["isError"], true, "{r}");
        r["result"]["content"][0]["text"].as_str().unwrap().to_owned()
    };
    assert!(fail(&mut s, "create_shape", json!({"form": "star", "title": ""})).contains("is not one of rect, rounded, ellipse, diamond"));
    assert!(fail(&mut s, "create_shape", json!({"form": "rect", "title": "", "x": 1})).contains("both x and y"));
    assert!(fail(&mut s, "update_node", json!({"id": note["id"], "form": "rect"})).contains("only a shape has a form"));
    assert!(fail(&mut s, "update_node", json!({"id": id, "body": "text"})).contains("a shape has no body"));
    let group = s.call("create_group", json!({"title": "G", "node_ids": [note["id"]]}));
    assert!(fail(&mut s, "update_node", json!({"id": group["id"], "color": "blue"})).contains("only a note or a shape has a color"));
}
