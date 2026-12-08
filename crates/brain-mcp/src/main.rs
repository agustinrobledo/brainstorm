mod tools;

use anyhow::Result;
use brain_core::Store;
use serde_json::{Value, json};
use std::io::{BufRead, Write};
use std::thread::JoinHandle;
use tools::{Registry, ToolError};

/// Everything a tool handler may touch. Capture workers spawned by `add_link`
/// are joined at exit so a piped session still finishes its screenshots.
pub struct Ctx {
    pub store: Store,
    pub workers: Vec<JoinHandle<()>>,
}

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;

fn rpc_error(id: Value, code: i64, message: impl Into<String>) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message.into()}})
}

fn rpc_result(id: Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

/// `None` means the message was a notification and gets no reply.
fn handle(ctx: &mut Ctx, registry: &Registry, msg: &Value) -> Option<Value> {
    let Some(method) = msg.get("method").and_then(Value::as_str) else {
        return Some(rpc_error(msg.get("id").cloned().unwrap_or(Value::Null), INVALID_REQUEST, "missing method"));
    };
    let id = msg.get("id").cloned()?;
    let params = msg.get("params").cloned().unwrap_or(Value::Null);
    Some(match method {
        "initialize" => {
            let version = params.get("protocolVersion").cloned().unwrap_or(json!("2024-11-05"));
            rpc_result(
                id,
                json!({
                    "protocolVersion": version,
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": "brainstorm", "version": env!("CARGO_PKG_VERSION")},
                }),
            )
        }
        "ping" => rpc_result(id, json!({})),
        "tools/list" => rpc_result(id, json!({"tools": registry.list()})),
        "tools/call" => {
            let Some(name) = params.get("name").and_then(Value::as_str) else {
                return Some(rpc_error(id, INVALID_PARAMS, "missing tool name"));
            };
            let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            match follow_open_board(ctx).map_err(ToolError::Failed).and_then(|()| registry.call(ctx, name, args)) {
                Ok(v) => rpc_result(id, text_content(&v, false)),
                Err(ToolError::Unknown) => rpc_error(id, INVALID_PARAMS, format!("unknown tool {name:?}")),
                Err(ToolError::Failed(e)) => rpc_result(id, text_content(&json!(format!("{e:#}")), true)),
            }
        }
        _ => rpc_error(id, METHOD_NOT_FOUND, format!("method not found: {method}")),
    })
}

fn follow_open_board(ctx: &mut Ctx) -> Result<()> {
    let board = ctx.store.active_board()?;
    ctx.store.use_board(&board)
}

fn text_content(v: &Value, is_error: bool) -> Value {
    let text = match v {
        Value::String(s) => s.clone(),
        other => serde_json::to_string_pretty(other).unwrap_or_default(),
    };
    json!({"content": [{"type": "text", "text": text}], "isError": is_error})
}

fn main() -> Result<()> {
    let mut ctx = Ctx { store: Store::open_default()?, workers: Vec::new() };
    let registry = Registry::new();
    let stdin = std::io::stdin().lock();
    let mut stdout = std::io::stdout().lock();
    eprintln!("brainstorm mcp: data at {}", brain_core::data_dir().display());

    for line in stdin.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(msg) => handle(&mut ctx, &registry, &msg),
            Err(e) => Some(rpc_error(Value::Null, PARSE_ERROR, e.to_string())),
        };
        if let Some(reply) = reply {
            writeln!(stdout, "{reply}")?;
            stdout.flush()?;
        }
    }
    for w in ctx.workers {
        let _ = w.join();
    }
    Ok(())
}
