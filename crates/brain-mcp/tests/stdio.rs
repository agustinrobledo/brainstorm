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
        ["search", "get_node", "list_nodes", "create_note", "add_link", "update_node", "connect", "disconnect", "delete_node"]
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
    assert_eq!(hits[0]["snippet"], "References borrow without owning.");

    let got = s.call("get_node", json!({"id": a_id}));
    assert_eq!(got["body"], "Each value has one owner.");
    assert_eq!(got["neighbors"], json!([{"id": b_id, "title": "Borrowing", "label": "builds on", "direction": "in"}]));

    s.call("update_node", json!({"id": a_id, "append": "Moves transfer ownership."}));
    let got = s.call("get_node", json!({"id": a_id}));
    assert_eq!(got["body"], "Each value has one owner.\n\nMoves transfer ownership.");

    let link = s.call("add_link", json!({"url": "example.com", "note": "reference", "connect_to": [{"id": a_id}]}));
    assert_eq!(link["kind"], "link");
    assert_eq!(link["url"], "https://example.com");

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
