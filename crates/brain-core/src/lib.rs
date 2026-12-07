mod capture;
mod store;

pub use capture::{capture_page, fetch_title, run_capture_worker};
pub use store::Store;

use serde::Serialize;
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(transparent)]
pub struct NodeId(pub String);

impl NodeId {
    pub fn new() -> Self {
        Self(uuid::Uuid::now_v7().to_string())
    }
}

impl std::fmt::Display for NodeId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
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
}

/// Lifecycle of a link's page capture. Transitions:
/// Pending -> Capturing (a worker claims it) -> Ready | Failed.
/// A Capturing claim older than `CLAIM_TIMEOUT_SECS` is treated as Pending again,
/// so a crashed worker never strands a node.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Shot {
    Pending,
    Capturing,
    Ready { path: PathBuf },
    Failed { error: String },
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum NodeKind {
    Note,
    Link { url: String, shot: Shot },
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Node {
    pub id: NodeId,
    pub kind: NodeKind,
    pub title: String,
    /// Markdown. For links it is the user's annotation about the page.
    pub body: String,
    pub rect: Rect,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Edge {
    pub from: NodeId,
    pub to: NodeId,
    pub label: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Graph {
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
}

pub const NOTE_SIZE: (f32, f32) = (280.0, 180.0);
pub const LINK_SIZE: (f32, f32) = (320.0, 260.0);
pub const CLAIM_TIMEOUT_SECS: i64 = 120;

/// `$BRAIN_HOME`, else `~/Library/Application Support/secondbrain` (platform data dir).
pub fn data_dir() -> PathBuf {
    std::env::var_os("BRAIN_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| dirs::data_dir().expect("no data dir").join("secondbrain"))
}
