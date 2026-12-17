use crate::{
    Board, BoardId, INBOX, VIEW_SLOTS, View, CLAIM_TIMEOUT_SECS, Edge, FILE_SIZE, Graph, IMAGE_SIZE, Job, LINK_SIZE,
    NOTE_SIZE, Form, Hue, Node, NodeId, NodeKind, Origin, Rect, SHAPE_SIZE, Shot, mentions,
};
use anyhow::{Context, Result, bail};
use rusqlite::types::Value;
use serde::{Deserialize, Serialize};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, TransactionBehavior, params, params_from_iter};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// One SQLite file is the single source of truth shared by the app and the MCP
/// server. SQLite serializes the writers; readers notice foreign commits through
/// `data_version`.
///
/// A store looks at one board at a time: `graph` and the `create_*` calls work
/// on it. Reads by id, search and edits work across boards.
pub struct Store {
    conn: Connection,
    dir: PathBuf,
    board: BoardId,
}

/// Bumped with every schema change; `migrate` walks a database up to it.
const SCHEMA_VERSION: i64 = 9;

/// The name of the board that takes the nodes of a database from before boards.
pub const FIRST_BOARD: &str = "Brainstorm";

fn nodes_v1_ddl(name: &str) -> String {
    format!(
        "CREATE TABLE {name} (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL CHECK (kind IN ('note','link','image','file','group')),
    title TEXT NOT NULL DEFAULT '',
    title_is_placeholder INTEGER NOT NULL DEFAULT 0,
    body TEXT NOT NULL DEFAULT '',
    source TEXT,
    x REAL NOT NULL, y REAL NOT NULL, w REAL NOT NULL, h REAL NOT NULL,
    shot_state TEXT CHECK (shot_state IN ('pending','capturing','ready','failed')),
    shot_detail TEXT,
    shot_claimed_at INTEGER,
    aspect REAL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);"
    )
}

fn nodes_ddl(name: &str) -> String {
    format!(
        "CREATE TABLE {name} (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL CHECK (kind IN ('note','link','image','file','group')),
    board TEXT NOT NULL REFERENCES boards(id) ON DELETE CASCADE,
    title TEXT NOT NULL DEFAULT '',
    title_is_placeholder INTEGER NOT NULL DEFAULT 0,
    body TEXT NOT NULL DEFAULT '',
    source TEXT,
    x REAL NOT NULL, y REAL NOT NULL, w REAL NOT NULL, h REAL NOT NULL,
    shot_state TEXT CHECK (shot_state IN ('pending','capturing','ready','failed')),
    shot_detail TEXT,
    shot_claimed_at INTEGER,
    aspect REAL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);"
    )
}

fn nodes_v6_ddl(name: &str) -> String {
    format!(
        "CREATE TABLE {name} (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL CHECK (kind IN ('note','link','image','file','group')),
    board TEXT NOT NULL REFERENCES boards(id) ON DELETE CASCADE,
    title TEXT NOT NULL DEFAULT '',
    title_is_placeholder INTEGER NOT NULL DEFAULT 0,
    body TEXT NOT NULL DEFAULT '',
    source TEXT,
    x REAL NOT NULL, y REAL NOT NULL, w REAL NOT NULL, h REAL NOT NULL,
    shot_state TEXT CHECK (shot_state IN ('pending','capturing','ready','failed','no_picture')),
    shot_detail TEXT,
    shot_claimed_at INTEGER,
    aspect REAL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    cover TEXT,
    origin TEXT NOT NULL DEFAULT 'user' CHECK (origin IN ('user','claude')),
    content TEXT,
    pdf INTEGER NOT NULL DEFAULT 0
);"
    )
}

fn nodes_v9_ddl(name: &str) -> String {
    format!(
        "CREATE TABLE {name} (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL CHECK (kind IN ('note','link','image','file','group','shape')),
    board TEXT NOT NULL REFERENCES boards(id) ON DELETE CASCADE,
    title TEXT NOT NULL DEFAULT '',
    title_is_placeholder INTEGER NOT NULL DEFAULT 0,
    body TEXT NOT NULL DEFAULT '',
    source TEXT,
    x REAL NOT NULL, y REAL NOT NULL, w REAL NOT NULL, h REAL NOT NULL,
    shot_state TEXT CHECK (shot_state IN ('pending','capturing','ready','failed','no_picture')),
    shot_detail TEXT,
    shot_claimed_at INTEGER,
    aspect REAL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    cover TEXT,
    origin TEXT NOT NULL DEFAULT 'user' CHECK (origin IN ('user','claude')),
    content TEXT,
    pdf INTEGER NOT NULL DEFAULT 0,
    form TEXT CHECK (form IN ('rect','rounded','ellipse','diamond')),
    color TEXT CHECK (color IN ('yellow','blue','purple','orange','pink','green')),
    CHECK ((kind = 'shape') = (form IS NOT NULL))
);"
    )
}

/// The columns a snapshot row holds, in order. New ones go last: a row saved
/// before they existed is shorter, and `Snapshot::from_json` pads it.
const NODE_COLUMNS: [&str; 23] = [
    "id", "kind", "board", "title", "title_is_placeholder", "body", "source", "x", "y", "w", "h",
    "shot_state", "shot_detail", "shot_claimed_at", "aspect", "created_at", "updated_at", "cover", "origin",
    "content", "pdf", "form", "color",
];

const EDGES_DDL: &str = "
CREATE TABLE IF NOT EXISTS edges (
    src TEXT NOT NULL REFERENCES nodes(id) ON DELETE CASCADE,
    dst TEXT NOT NULL REFERENCES nodes(id) ON DELETE CASCADE,
    label TEXT,
    PRIMARY KEY (src, dst)
);
";

const FTS_DDL: &str = "
CREATE VIRTUAL TABLE nodes_fts USING fts5(
    id UNINDEXED, title, body, source, content,
    tokenize = 'unicode61 remove_diacritics 2'
);
CREATE TRIGGER nodes_fts_insert AFTER INSERT ON nodes BEGIN
    INSERT INTO nodes_fts (id, title, body, source, content)
        VALUES (new.id, new.title, new.body, COALESCE(new.source, ''), COALESCE(new.content, ''));
END;
CREATE TRIGGER nodes_fts_delete AFTER DELETE ON nodes BEGIN
    DELETE FROM nodes_fts WHERE id = old.id;
END;
CREATE TRIGGER nodes_fts_update AFTER UPDATE OF title, body, source, content ON nodes BEGIN
    DELETE FROM nodes_fts WHERE id = old.id;
    INSERT INTO nodes_fts (id, title, body, source, content)
        VALUES (new.id, new.title, new.body, COALESCE(new.source, ''), COALESCE(new.content, ''));
END;
";

/// Link screenshots are always 1280x800.
const LEGACY_SHOT_ASPECT: f32 = 1.6;

/// Brings the database to `SCHEMA_VERSION`, one version at a time. SQLite
/// cannot alter a CHECK or add a column that references another table with a
/// default, so those steps rebuild `nodes`. Runs in one IMMEDIATE transaction
/// that re-reads the version, so two processes opening an old database at once
/// migrate it exactly once.
fn migrate(conn: &Connection) -> Result<()> {
    let version = |conn: &Connection| conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0));
    if version(conn)? >= SCHEMA_VERSION {
        return Ok(());
    }
    // A no-op inside a transaction, so it has to be set before BEGIN.
    conn.execute_batch("PRAGMA foreign_keys=OFF")?;
    let migrated = (|| -> Result<()> {
        let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
        let at = version(&tx)?;
        if at < 1 {
            migrate_to_v1(&tx)?;
        }
        if at < 2 {
            migrate_to_v2(&tx)?;
        }
        if at < 3 {
            migrate_to_v3(&tx)?;
        }
        if at < 4 {
            migrate_to_v4(&tx)?;
        }
        if at < 5 {
            migrate_to_v5(&tx)?;
        }
        if at < 6 {
            migrate_to_v6(&tx)?;
        }
        if at < 7 {
            migrate_to_v7(&tx)?;
        }
        if at < 8 {
            migrate_to_v8(&tx)?;
        }
        if at < 9 {
            migrate_to_v9(&tx)?;
        }
        tx.execute_batch(&format!("PRAGMA user_version = {SCHEMA_VERSION}"))?;
        Ok(tx.commit()?)
    })();
    conn.execute_batch("PRAGMA foreign_keys=ON")?;
    migrated
}

fn migrate_to_v1(tx: &Transaction) -> Result<()> {
    let had_nodes = tx
        .query_row("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'nodes'", [], |_| Ok(()))
        .optional()?
        .is_some();
    if had_nodes {
        tx.execute_batch(&nodes_v1_ddl("nodes_new"))?;
        tx.execute(
            "INSERT INTO nodes_new (id, kind, title, title_is_placeholder, body, source, x, y, w, h, \
             shot_state, shot_detail, shot_claimed_at, aspect, created_at, updated_at) \
             SELECT id, kind, title, title_is_placeholder, body, url, x, y, w, h, \
             shot_state, shot_detail, shot_claimed_at, \
             CASE WHEN shot_state = 'ready' THEN ?1 END, created_at, updated_at FROM nodes",
            [LEGACY_SHOT_ASPECT],
        )?;
        tx.execute_batch("DROP TABLE nodes; ALTER TABLE nodes_new RENAME TO nodes;")?;
    } else {
        tx.execute_batch(&nodes_v1_ddl("nodes"))?;
    }
    tx.execute_batch(EDGES_DDL)?;
    Ok(())
}

fn migrate_to_v2(tx: &Transaction) -> Result<()> {
    tx.execute_batch(
        "CREATE TABLE boards (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            created_at INTEGER NOT NULL
        );
        CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);",
    )?;
    let first = BoardId::new();
    tx.execute("INSERT INTO boards (id, name, created_at) VALUES (?1, ?2, ?3)", params![first.0, FIRST_BOARD, now()])?;
    tx.execute("INSERT INTO meta (key, value) VALUES ('active_board', ?1)", [&first.0])?;

    // The columns a v1 table has: every one but those later versions added.
    let columns =
        NODE_COLUMNS.iter().filter(|c| !["board", "cover", "origin", "content", "pdf", "form", "color"].contains(*c)).copied().collect::<Vec<_>>().join(", ");
    tx.execute_batch(&nodes_ddl("nodes_new"))?;
    tx.execute(&format!("INSERT INTO nodes_new (board, {columns}) SELECT ?1, {columns} FROM nodes"), [&first.0])?;
    tx.execute_batch(
        "DROP TABLE nodes; ALTER TABLE nodes_new RENAME TO nodes;
         CREATE INDEX nodes_by_board ON nodes (board);
         ALTER TABLE edges ADD COLUMN mention INTEGER NOT NULL DEFAULT 0;",
    )?;
    Ok(())
}

/// A note's cover: a picture in `shots/` shown above its title.
fn migrate_to_v3(tx: &Transaction) -> Result<()> {
    tx.execute_batch("ALTER TABLE nodes ADD COLUMN cover TEXT;")?;
    Ok(())
}

/// Who made a node. Every node from before this was the user's.
fn migrate_to_v4(tx: &Transaction) -> Result<()> {
    tx.execute_batch("ALTER TABLE nodes ADD COLUMN origin TEXT NOT NULL DEFAULT 'user' CHECK (origin IN ('user','claude'));")?;
    Ok(())
}

/// What Claude changed, newest last: enough to show it, and to undo it.
fn migrate_to_v5(tx: &Transaction) -> Result<()> {
    tx.execute_batch(
        "CREATE TABLE activity (
            seq INTEGER PRIMARY KEY AUTOINCREMENT,
            at INTEGER NOT NULL,
            board TEXT NOT NULL,
            summary TEXT NOT NULL,
            before TEXT NOT NULL,
            after TEXT NOT NULL
        );",
    )?;
    Ok(())
}

/// The readable text of what a link or PDF points at, a flag for links that
/// serve a PDF, and a shot state for links with no picture. SQLite cannot widen a CHECK, so `nodes` is rebuilt,
/// and a full-text table cannot gain a column, so the index is too. Earlier
/// versions did not build it: this is the one place it is made.
fn migrate_to_v6(tx: &Transaction) -> Result<()> {
    tx.execute_batch("DROP TABLE IF EXISTS nodes_fts;")?;
    tx.execute_batch(&nodes_v6_ddl("nodes_new"))?;
    let columns = NODE_COLUMNS.iter().filter(|c| !["content", "pdf", "form", "color"].contains(*c)).copied().collect::<Vec<_>>().join(", ");
    tx.execute_batch(&format!(
        "INSERT INTO nodes_new ({columns}) SELECT {columns} FROM nodes;
         DROP TABLE nodes; ALTER TABLE nodes_new RENAME TO nodes;
         CREATE INDEX nodes_by_board ON nodes (board);"
    ))?;
    tx.execute_batch(FTS_DDL)?;
    tx.execute_batch(
        "INSERT INTO nodes_fts (id, title, body, source, content) \
         SELECT id, title, body, COALESCE(source, ''), COALESCE(content, '') FROM nodes",
    )?;
    Ok(())
}

/// Saved views, up to nine per board, gone with their board.
fn migrate_to_v7(tx: &Transaction) -> Result<()> {
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS views (
            board TEXT NOT NULL REFERENCES boards(id) ON DELETE CASCADE,
            slot INTEGER NOT NULL CHECK (slot BETWEEN 1 AND 9),
            name TEXT NOT NULL,
            x REAL NOT NULL, y REAL NOT NULL, zoom REAL NOT NULL,
            PRIMARY KEY (board, slot)
        );",
    )?;
    Ok(())
}

/// Deleted nodes, each as the snapshot that brings it back with its edges.
fn migrate_to_v8(tx: &Transaction) -> Result<()> {
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS trash (
            id TEXT PRIMARY KEY,
            deleted_at INTEGER NOT NULL,
            snapshot TEXT NOT NULL
        );",
    )?;
    Ok(())
}

/// Shapes and colors. SQLite cannot widen a CHECK, so `nodes` is rebuilt, and
/// dropping it drops the full-text triggers, so the index is made again as v6 did.
fn migrate_to_v9(tx: &Transaction) -> Result<()> {
    tx.execute_batch("DROP TABLE IF EXISTS nodes_fts;")?;
    tx.execute_batch(&nodes_v9_ddl("nodes_new"))?;
    let columns = NODE_COLUMNS.iter().filter(|c| !["form", "color"].contains(*c)).copied().collect::<Vec<_>>().join(", ");
    tx.execute_batch(&format!(
        "INSERT INTO nodes_new ({columns}) SELECT {columns} FROM nodes;
         DROP TABLE nodes; ALTER TABLE nodes_new RENAME TO nodes;
         CREATE INDEX nodes_by_board ON nodes (board);"
    ))?;
    tx.execute_batch(FTS_DDL)?;
    tx.execute_batch(
        "INSERT INTO nodes_fts (id, title, body, source, content) \
         SELECT id, title, body, COALESCE(source, ''), COALESCE(content, '') FROM nodes",
    )?;
    Ok(())
}

/// How long a deleted node waits in the trash.
pub const TRASH_DAYS: i64 = 30;
/// How many daily backups are kept. Fewer days than the trash keeps, so
/// every picture a backup refers to is still in `shots/`.
pub const BACKUP_DAYS: usize = 14;

/// A node in the trash.
#[derive(Clone, Debug, PartialEq)]
pub struct Trashed {
    pub node: Node,
    /// Unix seconds.
    pub deleted_at: i64,
}

/// An empty note holds nothing to miss: it is deleted, not kept. An empty
/// shape is a drawing, so it stays.
fn worth_keeping(n: &Node) -> bool {
    n.kind != NodeKind::Note || !n.title.trim().is_empty() || !n.body.trim().is_empty() || n.cover.is_some()
}

/// The `y-m-d` of a unix day, in UTC (Howard Hinnant's civil_from_days).
fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// How many activity rows are kept.
const ACTIVITY_LIMIT: i64 = 200;

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as i64
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() as i64
}

/// A node found by `Store::search`, with the words that matched marked.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Hit {
    pub node: Node,
    /// A short stretch of the text that matched, with each match between
    /// `MATCH_START` and `MATCH_END`. Empty when only the title matched.
    pub snippet: String,
}

pub const MATCH_START: char = '\u{2}';
pub const MATCH_END: char = '\u{3}';

/// What some nodes and the edges at them were at one moment. Restoring it
/// puts them back as they were: a node it lists as absent is deleted, a
/// present one is written back whole, and the edges at them are replaced by
/// the ones it kept. Undo is a restore of the moment before, redo of the one
/// after.
#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    ids: Vec<NodeId>,
    rows: Vec<Vec<Value>>,
    edges: Vec<(String, String, Option<String>, bool)>,
}

impl Snapshot {
    /// Adds nodes that did not exist at that moment, so restoring it removes them.
    pub fn with_absent(mut self, ids: impl IntoIterator<Item = NodeId>) -> Self {
        for id in ids {
            if !self.ids.contains(&id) {
                self.ids.push(id);
            }
        }
        self
    }

    pub fn ids(&self) -> &[NodeId] {
        &self.ids
    }

    /// Whether `id` existed at that moment.
    pub fn has(&self, id: &NodeId) -> bool {
        self.rows.iter().any(|r| matches!(&r[0], Value::Text(t) if *t == id.0))
    }

    /// The ids that existed at that moment.
    pub fn present(&self) -> Vec<NodeId> {
        self.ids.iter().filter(|id| self.has(id)).cloned().collect()
    }

    /// The board the first present node was on.
    pub fn board(&self) -> Option<BoardId> {
        self.rows.first().and_then(|row| match &row[2] {
            Value::Text(board) => Some(BoardId(board.clone())),
            _ => None,
        })
    }
}

/// One SQLite value, named so the JSON says which it was.
#[derive(Serialize, Deserialize)]
enum Cell {
    Null,
    Integer(i64),
    Real(f64),
    Text(String),
    Blob(Vec<u8>),
}

#[derive(Serialize, Deserialize)]
struct SnapshotJson {
    ids: Vec<String>,
    rows: Vec<Vec<Cell>>,
    edges: Vec<(String, String, Option<String>, bool)>,
}

impl Snapshot {
    fn to_json(&self) -> Result<String> {
        let cell = |v: &Value| match v {
            Value::Null => Cell::Null,
            Value::Integer(i) => Cell::Integer(*i),
            Value::Real(r) => Cell::Real(*r),
            Value::Text(t) => Cell::Text(t.clone()),
            Value::Blob(b) => Cell::Blob(b.clone()),
        };
        Ok(serde_json::to_string(&SnapshotJson {
            ids: self.ids.iter().map(|id| id.0.clone()).collect(),
            rows: self.rows.iter().map(|row| row.iter().map(cell).collect()).collect(),
            edges: self.edges.clone(),
        })?)
    }

    fn from_json(json: &str) -> Result<Self> {
        let cell = |c: Cell| match c {
            Cell::Null => Value::Null,
            Cell::Integer(i) => Value::Integer(i),
            Cell::Real(r) => Value::Real(r),
            Cell::Text(t) => Value::Text(t),
            Cell::Blob(b) => Value::Blob(b),
        };
        let json: SnapshotJson = serde_json::from_str(json).context("reading a snapshot")?;
        Ok(Snapshot {
            ids: json.ids.into_iter().map(NodeId).collect(),
            rows: json.rows.into_iter().map(|row| row.into_iter().map(cell).collect()).collect(),
            edges: json.edges,
        })
    }
}

/// A saved row with the columns added since it was taken left empty.
fn padded(row: &[Value]) -> Vec<Value> {
    let mut row = row.to_vec();
    row.resize(NODE_COLUMNS.len(), Value::Null);
    row
}

/// One change Claude made, from the MCP server or from Ask Claude in the app.
#[derive(Clone, Debug, PartialEq)]
pub struct Activity {
    pub seq: i64,
    /// Unix milliseconds.
    pub at: i64,
    pub board: BoardId,
    pub summary: String,
    pub before: Snapshot,
    pub after: Snapshot,
}

fn row_to_activity(r: &Row) -> rusqlite::Result<(i64, i64, String, String, String, String)> {
    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))
}

const SELECT_ACTIVITY: &str = "SELECT seq, at, board, summary, before, after FROM activity";

impl Store {
    pub fn open_default() -> Result<Self> {
        Self::open(&crate::data_dir())
    }

    /// Opens the store on the active board.
    pub fn open(dir: &Path) -> Result<Self> {
        std::fs::create_dir_all(dir.join("shots"))?;
        let conn = Connection::open(dir.join("brain.db"))
            .with_context(|| format!("opening {}", dir.display()))?;
        conn.busy_timeout(Duration::from_secs(5))?;
        conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON;")?;
        migrate(&conn)?;
        conn.execute(
            "INSERT OR IGNORE INTO boards (id, name, created_at) VALUES (?1, 'Inbox', ?2)",
            params![INBOX, now()],
        )?;
        let mut store = Self { conn, dir: dir.to_path_buf(), board: BoardId(String::new()) };
        store.board = store.active_board()?;
        Ok(store)
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Where `back_up` keeps its copies of the database.
    pub fn backups_dir(&self) -> PathBuf {
        self.dir.join("backups")
    }

    /// Copies the database to `backups/brain-<date>.db` once a day (UTC),
    /// and keeps the newest `BACKUP_DAYS`. Returns the new copy, or `None`
    /// when today's is already there. A copy is whole or absent: it is
    /// written under another name and renamed.
    pub fn back_up(&self) -> Result<Option<PathBuf>> {
        let dir = self.backups_dir();
        std::fs::create_dir_all(&dir)?;
        let (y, m, d) = civil(now().div_euclid(86_400));
        let path = dir.join(format!("brain-{y:04}-{m:02}-{d:02}.db"));
        if path.exists() {
            return Ok(None);
        }
        let partial = dir.join("brain-partial.tmp");
        let _ = std::fs::remove_file(&partial);
        self.conn.execute("VACUUM INTO ?1", [partial.to_string_lossy()])?;
        std::fs::rename(&partial, &path)?;
        let mut copies: Vec<PathBuf> = std::fs::read_dir(&dir)?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("brain-")) && p.extension().is_some_and(|e| e == "db"))
            .collect();
        copies.sort();
        let extra = copies.len().saturating_sub(BACKUP_DAYS);
        for old in &copies[..extra] {
            std::fs::remove_file(old)?;
        }
        Ok(Some(path))
    }

    pub fn shot_path(&self, id: &NodeId, ext: &str) -> PathBuf {
        self.dir.join("shots").join(format!("{id}.{ext}"))
    }

    /// Changes whenever another connection commits. Poll it to detect edits made
    /// by the MCP server (or a second app window).
    pub fn data_version(&self) -> Result<i64> {
        Ok(self.conn.query_row("PRAGMA data_version", [], |r| r.get(0))?)
    }

    /// The board this store looks at.
    pub fn board(&self) -> &BoardId {
        &self.board
    }

    /// Looks at `board` from now on. The app's choice of board is `set_active_board`.
    pub fn use_board(&mut self, board: &BoardId) -> Result<()> {
        if !self.board_exists(board)? {
            bail!("board {board} not found");
        }
        self.board = board.clone();
        Ok(())
    }

    fn board_exists(&self, board: &BoardId) -> Result<bool> {
        Ok(self.conn.query_row("SELECT 1 FROM boards WHERE id = ?1", [&board.0], |_| Ok(())).optional()?.is_some())
    }

    /// The board the user has open in the app, so Claude adds to what they
    /// are looking at. Falls back to the oldest board if that one is gone,
    /// and makes a board if there is none.
    pub fn active_board(&self) -> Result<BoardId> {
        let saved: Option<String> =
            self.conn.query_row("SELECT value FROM meta WHERE key = 'active_board'", [], |r| r.get(0)).optional()?;
        if let Some(saved) = saved.map(BoardId)
            && !saved.is_inbox()
            && self.board_exists(&saved)?
        {
            return Ok(saved);
        }
        match self.boards()?.into_iter().next() {
            Some(board) => Ok(board.id),
            None => Ok(self.create_board(FIRST_BOARD)?.id),
        }
    }

    /// Looks at `board` and records it as the one the user has open. The
    /// inbox is never open.
    pub fn set_active_board(&mut self, board: &BoardId) -> Result<()> {
        if board.is_inbox() {
            bail!("the inbox cannot be the open board");
        }
        self.use_board(board)?;
        self.conn.execute(
            "INSERT INTO meta (key, value) VALUES ('active_board', ?1) \
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            [&board.0],
        )?;
        Ok(())
    }

    /// Every board, oldest first. The inbox is not one of them.
    pub fn boards(&self) -> Result<Vec<Board>> {
        let mut stmt = self.conn.prepare("SELECT id, name FROM boards WHERE id != ?1 ORDER BY created_at, id")?;
        let boards = stmt
            .query_map([INBOX], |r| Ok(Board { id: BoardId(r.get(0)?), name: r.get(1)? }))?
            .collect::<Result<_, _>>()?;
        Ok(boards)
    }

    pub fn create_board(&self, name: &str) -> Result<Board> {
        let board = Board { id: BoardId::new(), name: name.trim().to_owned() };
        self.conn.execute(
            "INSERT INTO boards (id, name, created_at) VALUES (?1, ?2, ?3)",
            params![board.id.0, board.name, now()],
        )?;
        Ok(board)
    }

    pub fn rename_board(&self, board: &BoardId, name: &str) -> Result<()> {
        if board.is_inbox() {
            bail!("the inbox cannot be renamed");
        }
        let n = self.conn.execute("UPDATE boards SET name = ?2 WHERE id = ?1", params![board.0, name.trim()])?;
        if n == 0 {
            bail!("board {board} not found");
        }
        Ok(())
    }

    /// The views saved on `board`, by slot.
    pub fn views(&self, board: &BoardId) -> Result<Vec<View>> {
        let mut stmt = self.conn.prepare("SELECT slot, name, x, y, zoom FROM views WHERE board = ?1 ORDER BY slot")?;
        let views = stmt
            .query_map([&board.0], |r| {
                Ok(View { slot: r.get(0)?, name: r.get(1)?, x: r.get(2)?, y: r.get(3)?, zoom: r.get(4)? })
            })?
            .collect::<Result<_, _>>()?;
        Ok(views)
    }

    /// Saves where `view` looks into its slot on `board`. A slot already in
    /// use keeps its name and takes the new position.
    pub fn save_view(&self, board: &BoardId, view: &View) -> Result<()> {
        if !(1..=VIEW_SLOTS).contains(&view.slot) {
            bail!("a view goes in a slot from 1 to {VIEW_SLOTS}, not {}", view.slot);
        }
        self.conn.execute(
            "INSERT INTO views (board, slot, name, x, y, zoom) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT (board, slot) DO UPDATE SET x = excluded.x, y = excluded.y, zoom = excluded.zoom",
            params![board.0, view.slot, view.name.trim(), view.x, view.y, view.zoom],
        )?;
        Ok(())
    }

    pub fn rename_view(&self, board: &BoardId, slot: u8, name: &str) -> Result<()> {
        let n = self.conn.execute(
            "UPDATE views SET name = ?3 WHERE board = ?1 AND slot = ?2",
            params![board.0, slot, name.trim()],
        )?;
        if n == 0 {
            bail!("no view in slot {slot}");
        }
        Ok(())
    }

    pub fn delete_view(&self, board: &BoardId, slot: u8) -> Result<()> {
        self.conn.execute("DELETE FROM views WHERE board = ?1 AND slot = ?2", params![board.0, slot])?;
        Ok(())
    }

    /// How many nodes `board` holds.
    pub fn board_size(&self, board: &BoardId) -> Result<usize> {
        let n: i64 = self.conn.query_row("SELECT COUNT(*) FROM nodes WHERE board = ?1", [&board.0], |r| r.get(0))?;
        Ok(n as usize)
    }

    /// Deletes `board`, and every node on it goes to the trash. The last
    /// board and the inbox cannot go. A
    /// store looking at it, or a deleted active board, moves to the oldest
    /// board left.
    pub fn delete_board(&mut self, board: &BoardId) -> Result<()> {
        if board.is_inbox() {
            bail!("the inbox cannot be deleted");
        }
        if self.boards()?.len() <= 1 {
            bail!("the last board cannot be deleted");
        }
        if !self.board_exists(board)? {
            bail!("board {board} not found");
        }
        let doomed: Vec<NodeId> = self.graph_of(board)?.nodes.into_iter().map(|n| n.id).collect();
        self.bin(&doomed)?;
        self.conn.execute("DELETE FROM boards WHERE id = ?1", [&board.0])?;
        let active = self.active_board()?;
        let looking = if &self.board == board { active.clone() } else { self.board.clone() };
        self.set_active_board(&active)?;
        self.board = looking;
        Ok(())
    }

    /// The nodes and edges of the board this store looks at.
    pub fn graph(&self) -> Result<Graph> {
        self.graph_of(&self.board)
    }

    pub fn graph_of(&self, board: &BoardId) -> Result<Graph> {
        let mut stmt = self.conn.prepare(&format!("{SELECT_NODE} WHERE board = ?1 ORDER BY created_at, id"))?;
        let nodes = stmt.query_map([&board.0], row_to_node)?.collect::<Result<_, _>>()?;
        let mut stmt = self.conn.prepare(
            "SELECT src, dst, label, mention FROM edges JOIN nodes ON nodes.id = edges.src WHERE nodes.board = ?1",
        )?;
        let edges = stmt.query_map([&board.0], row_to_edge)?.collect::<Result<_, _>>()?;
        Ok(Graph { nodes, edges })
    }

    /// What waits in the inbox, newest first.
    pub fn inbox(&self) -> Result<Vec<Node>> {
        let mut stmt = self.conn.prepare(&format!("{SELECT_NODE} WHERE board = ?1 ORDER BY created_at DESC, id DESC"))?;
        Ok(stmt.query_map([INBOX], row_to_node)?.collect::<Result<_, _>>()?)
    }

    /// Moves a node to `board` with its top-left at `at`. Edges stay inside
    /// one board, so it leaves its own behind and takes up the `[[mentions]]`
    /// of its new board.
    pub fn place(&self, id: &NodeId, board: &BoardId, at: (f32, f32)) -> Result<Node> {
        if board.is_inbox() {
            bail!("a node cannot be placed in the inbox");
        }
        if !self.board_exists(board)? {
            bail!("board {board} not found");
        }
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let n = tx.execute(
            "UPDATE nodes SET board = ?2, x = ?3, y = ?4, updated_at = ?5 WHERE id = ?1",
            params![id.0, board.0, at.0, at.1, now()],
        )?;
        ensure_found(n, id)?;
        tx.execute("DELETE FROM edges WHERE src = ?1 OR dst = ?1", [&id.0])?;
        self.sync_mentions_on_board(board)?;
        tx.commit()?;
        Ok(self.node(id)?.expect("just placed"))
    }

    pub fn node(&self, id: &NodeId) -> Result<Option<Node>> {
        Ok(self
            .conn
            .query_row(&format!("{SELECT_NODE} WHERE id = ?1"), [&id.0], row_to_node)
            .optional()?)
    }

    /// Nodes on every board whose title, body, url, path or page text holds every word of
    /// `query`, the best first. A word matches the start of a word in the text,
    /// accents aside. Text that only holds a word inside a longer one ("brain"
    /// in "secondbrain") comes after the word matches.
    pub fn search(&self, query: &str, limit: usize) -> Result<Vec<Hit>> {
        let terms: Vec<String> = query
            .split_whitespace()
            .filter(|t| t.chars().any(char::is_alphanumeric))
            .map(|t| format!("\"{}\"*", t.replace('"', "\"\"")))
            .collect();
        if terms.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare(
            "SELECT id, snippet(nodes_fts, -1, char(2), char(3), '…', 12) FROM nodes_fts \
             WHERE nodes_fts MATCH ?1 ORDER BY bm25(nodes_fts, 0.0, 10.0, 1.0, 2.0, 1.0) LIMIT ?2",
        )?;
        let ranked: Vec<(String, String)> = stmt
            .query_map(params![terms.join(" "), limit as i64], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?;
        let mut hits = Vec::new();
        for (id, snippet) in ranked {
            let Some(node) = self.node(&NodeId(id))? else { continue };
            let title_only = snippet.replace([MATCH_START, MATCH_END], "") == node.title;
            hits.push(Hit { snippet: if title_only { String::new() } else { snippet }, node });
        }

        if hits.len() < limit {
            let pattern = format!("%{}%", query.trim().replace('%', "\\%").replace('_', "\\_"));
            let mut stmt = self.conn.prepare(&format!(
                "{SELECT_NODE} WHERE title LIKE ?1 ESCAPE '\\' OR body LIKE ?1 ESCAPE '\\' \
                 OR source LIKE ?1 ESCAPE '\\' ORDER BY updated_at DESC LIMIT ?2"
            ))?;
            let found: Vec<Node> =
                stmt.query_map(params![pattern, limit as i64], row_to_node)?.collect::<Result<_, _>>()?;
            for node in found {
                if hits.len() < limit && !hits.iter().any(|h| h.node.id == node.id) {
                    hits.push(Hit { node, snippet: String::new() });
                }
            }
        }
        Ok(hits)
    }

    /// The nodes `ids` and every edge at them, as they are now. Ids that name
    /// no node are kept as absent.
    pub fn snapshot(&self, ids: &[NodeId]) -> Result<Snapshot> {
        let mut rows = Vec::new();
        let select = format!("SELECT {} FROM nodes WHERE id = ?1", NODE_COLUMNS.join(", "));
        let mut stmt = self.conn.prepare(&select)?;
        for id in ids {
            let row = stmt
                .query_row([&id.0], |r| (0..NODE_COLUMNS.len()).map(|i| r.get::<_, Value>(i)).collect::<rusqlite::Result<Vec<_>>>())
                .optional()?;
            rows.extend(row);
        }
        let mut edges = Vec::new();
        let mut stmt = self.conn.prepare("SELECT src, dst, label, mention FROM edges WHERE src = ?1 OR dst = ?1")?;
        for id in ids {
            for edge in stmt.query_map([&id.0], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))? {
                let edge = edge?;
                if !edges.contains(&edge) {
                    edges.push(edge);
                }
            }
        }
        let mut unique = Vec::new();
        for id in ids {
            if !unique.contains(id) {
                unique.push(id.clone());
            }
        }
        Ok(Snapshot { ids: unique, rows, edges })
    }

    /// Puts the nodes and edges of `snapshot` back as they were, in one
    /// transaction. A node whose board has since been deleted stays gone, and
    /// so does an edge to a node that no longer exists.
    pub fn restore(&self, snapshot: &Snapshot) -> Result<()> {
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let gone: Vec<NodeId> = snapshot.ids.iter().filter(|id| !snapshot.has(id)).cloned().collect();
        self.bin(&gone)?;
        for id in &gone {
            tx.execute("DELETE FROM nodes WHERE id = ?1", [&id.0])?;
        }
        let columns = NODE_COLUMNS.join(", ");
        let marks = (1..=NODE_COLUMNS.len()).map(|i| format!("?{i}")).collect::<Vec<_>>().join(", ");
        let updates = NODE_COLUMNS[1..].iter().map(|c| format!("{c} = excluded.{c}")).collect::<Vec<_>>().join(", ");
        let upsert = format!(
            "INSERT INTO nodes ({columns}) SELECT {marks} WHERE EXISTS (SELECT 1 FROM boards WHERE id = ?3) \
             ON CONFLICT (id) DO UPDATE SET {updates}"
        );
        for row in &snapshot.rows {
            tx.execute(&upsert, params_from_iter(padded(row)))?;
        }
        // Back on the canvas, out of the trash. One whose board is gone stays in it.
        for id in snapshot.present() {
            tx.execute("DELETE FROM trash WHERE id = ?1 AND EXISTS (SELECT 1 FROM nodes WHERE id = ?1)", [&id.0])?;
        }
        for id in &snapshot.ids {
            tx.execute("DELETE FROM edges WHERE src = ?1 OR dst = ?1", [&id.0])?;
        }
        for (src, dst, label, mention) in &snapshot.edges {
            tx.execute(
                "INSERT INTO edges (src, dst, label, mention) SELECT ?1, ?2, ?3, ?4 \
                 WHERE EXISTS (SELECT 1 FROM nodes WHERE id = ?1) AND EXISTS (SELECT 1 FROM nodes WHERE id = ?2) \
                 ON CONFLICT (src, dst) DO UPDATE SET label = excluded.label, mention = excluded.mention",
                params![src, dst, label, mention],
            )?;
        }
        Ok(tx.commit()?)
    }

    /// Records a change Claude made and returns its `seq`. Keeps the newest
    /// `ACTIVITY_LIMIT` rows.
    pub fn log_activity(&self, board: &BoardId, summary: &str, before: &Snapshot, after: &Snapshot) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO activity (at, board, summary, before, after) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![now_ms(), board.0, summary, before.to_json()?, after.to_json()?],
        )?;
        let seq = self.conn.last_insert_rowid();
        self.conn.execute("DELETE FROM activity WHERE seq <= ?1", [seq - ACTIVITY_LIMIT])?;
        Ok(seq)
    }

    /// The activity logged after `seq`, oldest first.
    pub fn activity_after(&self, seq: i64) -> Result<Vec<Activity>> {
        self.activity(&format!("{SELECT_ACTIVITY} WHERE seq > ?1 ORDER BY seq"), seq)
    }

    /// The newest `limit` rows of activity, newest first.
    pub fn recent_activity(&self, limit: usize) -> Result<Vec<Activity>> {
        self.activity(&format!("{SELECT_ACTIVITY} ORDER BY seq DESC LIMIT ?1"), limit as i64)
    }

    fn activity(&self, sql: &str, param: i64) -> Result<Vec<Activity>> {
        let mut stmt = self.conn.prepare(sql)?;
        let rows: Vec<_> = stmt.query_map([param], row_to_activity)?.collect::<Result<_, _>>()?;
        rows.into_iter()
            .map(|(seq, at, board, summary, before, after)| {
                Ok(Activity {
                    seq,
                    at,
                    board: BoardId(board),
                    summary,
                    before: Snapshot::from_json(&before)?,
                    after: Snapshot::from_json(&after)?,
                })
            })
            .collect()
    }

    /// The `seq` of the newest activity, 0 when there is none.
    pub fn last_activity_seq(&self) -> Result<i64> {
        Ok(self.conn.query_row("SELECT COALESCE(MAX(seq), 0) FROM activity", [], |r| r.get(0))?)
    }

    /// Empties the trash of what waited `TRASH_DAYS`, then deletes the files
    /// in `shots/` whose node is gone from the canvas and the trash both.
    /// Deleting a node keeps its files so an undo can bring it back whole;
    /// the app calls this when it starts, before there is anything to undo.
    pub fn purge_orphan_shots(&self) -> Result<usize> {
        self.conn.execute("DELETE FROM trash WHERE deleted_at < ?1", [now() - TRASH_DAYS * 86_400])?;
        let mut stmt = self.conn.prepare("SELECT id FROM nodes UNION SELECT id FROM trash")?;
        let alive: HashSet<String> = stmt.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
        let mut purged = 0;
        for entry in std::fs::read_dir(self.dir.join("shots"))?.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some((owner, _)) = name.split_once('.') else { continue };
            if !alive.contains(owner) && std::fs::remove_file(entry.path()).is_ok() {
                purged += 1;
            }
        }
        Ok(purged)
    }

    /// `at` is the top-left corner; `None` places the node in free space.
    pub fn create_note(&self, title: &str, body: &str, at: Option<(f32, f32)>) -> Result<Node> {
        let id = NodeId::new();
        let (x, y) = match at {
            Some(p) => p,
            None => self.free_spot()?,
        };
        let t = now();
        self.conn.execute(
            "INSERT INTO nodes (id, kind, board, title, body, x, y, w, h, created_at, updated_at) \
             VALUES (?1, 'note', ?9, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)",
            params![id.0, title, body, x, y, NOTE_SIZE.0, NOTE_SIZE.1, t, self.board.0],
        )?;
        self.sync_mentions(&id)?;
        Ok(self.node(&id)?.expect("just inserted"))
    }

    /// A shape of `form` with `title` centered on it. `at` is the top-left corner.
    pub fn create_shape(&self, form: Form, title: &str, at: Option<(f32, f32)>) -> Result<Node> {
        let id = NodeId::new();
        let (x, y) = match at {
            Some(p) => p,
            None => self.free_spot()?,
        };
        let t = now();
        self.conn.execute(
            "INSERT INTO nodes (id, kind, board, title, form, x, y, w, h, created_at, updated_at) \
             VALUES (?1, 'shape', ?9, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)",
            params![id.0, title, form.as_str(), x, y, SHAPE_SIZE.0, SHAPE_SIZE.1, t, self.board.0],
        )?;
        Ok(self.node(&id)?.expect("just inserted"))
    }

    /// Creates a link node in `Pending`; a capture worker fills in the screenshot.
    pub fn create_link(
        &self,
        url: &str,
        title: Option<&str>,
        body: &str,
        at: Option<(f32, f32)>,
    ) -> Result<Node> {
        let url = normalize_url(url)?;
        let id = NodeId::new();
        let (x, y) = match at {
            Some(p) => p,
            None => self.free_spot()?,
        };
        let t = now();
        let placeholder = title.is_none();
        let title = title.map(str::to_owned).unwrap_or_else(|| host_of(&url));
        self.conn.execute(
            "INSERT INTO nodes (id, kind, board, title, title_is_placeholder, body, source, x, y, w, h, shot_state, created_at, updated_at) \
             VALUES (?1, 'link', ?11, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 'pending', ?10, ?10)",
            params![id.0, title, placeholder, body, url, x, y, LINK_SIZE.0, LINK_SIZE.1, t, self.board.0],
        )?;
        Ok(self.node(&id)?.expect("just inserted"))
    }

    /// Copies `bytes` into the data dir; the node starts `Ready` at its natural aspect.
    /// `ext` is the format's extension ("png", "jpg").
    pub fn create_image(&self, bytes: &[u8], ext: &str, at: Option<(f32, f32)>) -> Result<Node> {
        let ext = clean_ext(ext)?;
        let aspect = imagesize::blob_size(bytes).ok().and_then(aspect_of).context("not a readable image")?;
        let id = NodeId::new();
        let path = self.shot_path(&id, &ext);
        std::fs::write(&path, bytes)?;
        let (x, y) = match at {
            Some(p) => p,
            None => self.free_spot()?,
        };
        let t = now();
        self.conn.execute(
            "INSERT INTO nodes (id, kind, board, x, y, w, h, shot_state, shot_detail, aspect, created_at, updated_at) \
             VALUES (?1, 'image', ?9, ?2, ?3, ?4, ?5, 'ready', ?6, ?7, ?8, ?8)",
            params![id.0, x, y, IMAGE_SIZE.0, IMAGE_SIZE.0 / aspect, path.to_string_lossy(), aspect, t, self.board.0],
        )?;
        Ok(self.node(&id)?.expect("just inserted"))
    }

    /// Copies a picture placed inside `owner`'s body into the data dir and
    /// returns where it now lives. `purge_orphan_shots` removes it once its owner is gone.
    pub fn save_attachment(&self, owner: &NodeId, bytes: &[u8], ext: &str) -> Result<PathBuf> {
        let ext = clean_ext(ext)?;
        imagesize::blob_size(bytes).ok().and_then(aspect_of).context("not a readable image")?;
        // `delete_node` removes every `{owner}.*` in `shots/`.
        let path = self.dir.join("shots").join(format!("{owner}.{}.{ext}", NodeId::new()));
        std::fs::write(&path, bytes)?;
        Ok(path)
    }

    /// Creates an image node in `Pending`; a capture worker downloads it.
    pub fn create_image_url(&self, url: &str, at: Option<(f32, f32)>) -> Result<Node> {
        let url = normalize_url(url)?;
        let id = NodeId::new();
        let (x, y) = match at {
            Some(p) => p,
            None => self.free_spot()?,
        };
        let t = now();
        self.conn.execute(
            "INSERT INTO nodes (id, kind, board, source, x, y, w, h, shot_state, created_at, updated_at) \
             VALUES (?1, 'image', ?8, ?2, ?3, ?4, ?5, ?6, 'pending', ?7, ?7)",
            params![id.0, url, x, y, IMAGE_SIZE.0, IMAGE_SIZE.1, t, self.board.0],
        )?;
        Ok(self.node(&id)?.expect("just inserted"))
    }

    /// References `path` without copying it, titled by its file name. Pending until
    /// a capture worker has its thumbnail.
    pub fn create_file(&self, path: &Path, at: Option<(f32, f32)>) -> Result<Node> {
        let path = std::path::absolute(path)?;
        if !path.is_file() {
            bail!("{} is not a file", path.display());
        }
        let title = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let id = NodeId::new();
        let (x, y) = match at {
            Some(p) => p,
            None => self.free_spot()?,
        };
        let t = now();
        self.conn.execute(
            "INSERT INTO nodes (id, kind, board, title, source, x, y, w, h, shot_state, created_at, updated_at) \
             VALUES (?1, 'file', ?9, ?2, ?3, ?4, ?5, ?6, ?7, 'pending', ?8, ?8)",
            params![id.0, title, path.to_string_lossy(), x, y, FILE_SIZE.0, FILE_SIZE.1, t, self.board.0],
        )?;
        Ok(self.node(&id)?.expect("just inserted"))
    }

    /// Points the file node `id` at `path` instead, for a file that moved.
    /// A title that was the old file's name becomes the new one's; one the
    /// user wrote stays. The thumbnail and text are read again from the new file.
    pub fn relink_file(&self, id: &NodeId, path: &Path) -> Result<()> {
        let path = std::path::absolute(path)?;
        if !path.is_file() {
            bail!("{} is not a file", path.display());
        }
        let node = self.node(id)?.with_context(|| format!("node {id} not found"))?;
        let NodeKind::File { path: old, .. } = &node.kind else { bail!("only a file node points at a file") };
        let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let title = if node.title == name(old) { name(&path) } else { node.title.clone() };
        self.conn.execute(
            "UPDATE nodes SET source = ?2, title = ?3, shot_state = 'pending', shot_detail = NULL, \
             shot_claimed_at = NULL, aspect = NULL, content = NULL, updated_at = ?4 WHERE id = ?1",
            params![id.0, path.to_string_lossy(), title, now()],
        )?;
        Ok(())
    }

    pub fn create_group(&self, title: &str, rect: Rect) -> Result<Node> {
        let id = NodeId::new();
        let t = now();
        self.conn.execute(
            "INSERT INTO nodes (id, kind, board, title, x, y, w, h, created_at, updated_at) \
             VALUES (?1, 'group', ?8, ?2, ?3, ?4, ?5, ?6, ?7, ?7)",
            params![id.0, title, rect.x, rect.y, rect.w, rect.h, t, self.board.0],
        )?;
        Ok(self.node(&id)?.expect("just inserted"))
    }

    /// Marks who made a node. Creates start as the user's.
    pub fn set_origin(&self, id: &NodeId, origin: Origin) -> Result<Node> {
        let value = match origin {
            Origin::User => "user",
            Origin::Claude => "claude",
        };
        let n = self.conn.execute("UPDATE nodes SET origin = ?2 WHERE id = ?1", params![id.0, value])?;
        ensure_found(n, id)?;
        Ok(self.node(id)?.expect("just updated"))
    }

    pub fn update_text(&self, id: &NodeId, title: Option<&str>, body: Option<&str>) -> Result<()> {
        let n = self.conn.execute(
            "UPDATE nodes SET title = COALESCE(?2, title), body = COALESCE(?3, body), \
             title_is_placeholder = title_is_placeholder AND ?2 IS NULL, \
             updated_at = ?4 WHERE id = ?1",
            params![id.0, title, body, now()],
        )?;
        ensure_found(n, id)?;
        if body.is_some() {
            self.sync_mentions(id)?;
        }
        if title.is_some() {
            self.sync_mentions_on_board(&self.node(id)?.expect("just updated").board)?;
        }
        Ok(())
    }

    /// Colors a note or shape, or hands the choice back to the app with `None`.
    pub fn set_color(&self, id: &NodeId, color: Option<Hue>) -> Result<()> {
        let node = self.node(id)?.with_context(|| format!("node {id} not found"))?;
        if !matches!(node.kind, NodeKind::Note | NodeKind::Shape { .. }) {
            bail!("only a note or a shape has a color");
        }
        let n = self.conn.execute(
            "UPDATE nodes SET color = ?2, updated_at = ?3 WHERE id = ?1",
            params![id.0, color.map(Hue::as_str), now()],
        )?;
        ensure_found(n, id)
    }

    /// Redraws a shape with another outline.
    pub fn set_form(&self, id: &NodeId, form: Form) -> Result<()> {
        let node = self.node(id)?.with_context(|| format!("node {id} not found"))?;
        if !matches!(node.kind, NodeKind::Shape { .. }) {
            bail!("only a shape has a form");
        }
        let n = self.conn.execute(
            "UPDATE nodes SET form = ?2, updated_at = ?3 WHERE id = ?1",
            params![id.0, form.as_str(), now()],
        )?;
        ensure_found(n, id)
    }

    /// Gives a note `picture` as its cover, copied into `shots/` as the
    /// note's own, or takes its cover away. The old picture's file stays,
    /// so an undo finds it.
    pub fn set_cover(&self, id: &NodeId, picture: Option<&Path>) -> Result<()> {
        let node = self.node(id)?.with_context(|| format!("node {id} not found"))?;
        if node.kind != NodeKind::Note {
            bail!("only a note has a cover");
        }
        let cover = match picture {
            Some(path) => {
                let ext = path.extension().and_then(|e| e.to_str()).context("the picture has no file extension")?;
                let bytes = std::fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
                Some(self.save_attachment(id, &bytes, ext)?.to_string_lossy().into_owned())
            }
            None => None,
        };
        let n = self.conn.execute(
            "UPDATE nodes SET cover = ?2, updated_at = ?3 WHERE id = ?1",
            params![id.0, cover, now()],
        )?;
        ensure_found(n, id)
    }

    fn sync_mentions_on_board(&self, board: &BoardId) -> Result<()> {
        let mut stmt = self.conn.prepare("SELECT id FROM nodes WHERE board = ?1 AND body LIKE '%[[%'")?;
        let linking: Vec<String> = stmt.query_map([&board.0], |r| r.get(0))?.collect::<Result<_, _>>()?;
        linking.into_iter().try_for_each(|id| self.sync_mentions(&NodeId(id)))
    }

    fn sync_mentions(&self, id: &NodeId) -> Result<()> {
        let Some(node) = self.node(id)? else { return Ok(()) };
        let titles = mentions(&node.body);
        let mut targets: Vec<String> = Vec::new();
        if !titles.is_empty() {
            let mut stmt = self.conn.prepare("SELECT id, title FROM nodes WHERE board = ?1 AND id != ?2 ORDER BY created_at, id")?;
            let named: Vec<(String, String)> =
                stmt.query_map(params![node.board.0, id.0], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
            for title in &titles {
                let key = title.to_lowercase();
                if let Some((target, _)) = named.iter().find(|(_, t)| t.trim().to_lowercase() == key)
                    && !targets.contains(target)
                {
                    targets.push(target.clone());
                }
            }
        }
        let mut stmt = self.conn.prepare("SELECT dst FROM edges WHERE src = ?1 AND mention = 1")?;
        let current: Vec<String> = stmt.query_map([&id.0], |r| r.get(0))?.collect::<Result<_, _>>()?;
        for gone in current.iter().filter(|d| !targets.contains(d)) {
            self.conn.execute("DELETE FROM edges WHERE src = ?1 AND dst = ?2 AND mention = 1", params![id.0, gone])?;
        }
        for target in targets.iter().filter(|t| !current.contains(t)) {
            self.conn.execute(
                "INSERT INTO edges (src, dst, label, mention) SELECT ?1, ?2, NULL, 1                  WHERE NOT EXISTS (SELECT 1 FROM edges WHERE (src = ?1 AND dst = ?2) OR (src = ?2 AND dst = ?1))",
                params![id.0, target],
            )?;
        }
        Ok(())
    }

    pub fn set_rect(&self, id: &NodeId, rect: Rect) -> Result<()> {
        let n = self.conn.execute(
            "UPDATE nodes SET x = ?2, y = ?3, w = ?4, h = ?5 WHERE id = ?1",
            params![id.0, rect.x, rect.y, rect.w, rect.h],
        )?;
        ensure_found(n, id)
    }

    /// Height only, so a concurrent move from another process is never undone.
    pub fn set_height(&self, id: &NodeId, h: f32) -> Result<()> {
        let n = self.conn.execute("UPDATE nodes SET h = ?2 WHERE id = ?1", params![id.0, h])?;
        ensure_found(n, id)
    }

    /// Deletes the node and its edges. The files it owns in `shots/` stay
    /// until `purge_orphan_shots`, so an undo finds them; a file node's own
    /// file lives elsewhere and is never touched.
    pub fn delete_node(&self, id: &NodeId) -> Result<()> {
        self.bin(std::slice::from_ref(id))?;
        let n = self.conn.execute("DELETE FROM nodes WHERE id = ?1", [&id.0])?;
        ensure_found(n, id)
    }

    /// Puts the nodes `ids` in the trash as they are now, with their edges,
    /// before they are deleted. Every way a node leaves the canvas goes
    /// through here, except an empty note's.
    fn bin(&self, ids: &[NodeId]) -> Result<()> {
        let t = now();
        for id in ids {
            let Some(node) = self.node(id)? else { continue };
            if worth_keeping(&node) {
                self.conn.execute(
                    "INSERT OR REPLACE INTO trash (id, deleted_at, snapshot) VALUES (?1, ?2, ?3)",
                    params![id.0, t, self.snapshot(std::slice::from_ref(id))?.to_json()?],
                )?;
            }
        }
        Ok(())
    }

    /// What is in the trash, most recently deleted first.
    pub fn trash(&self) -> Result<Vec<Trashed>> {
        let mut stmt = self.conn.prepare("SELECT deleted_at, snapshot FROM trash ORDER BY deleted_at DESC, rowid DESC")?;
        let rows: Vec<(i64, String)> = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
        let columns = SELECT_NODE.strip_suffix(" FROM nodes").expect("SELECT_NODE reads nodes");
        let aliased = NODE_COLUMNS.iter().enumerate().map(|(i, c)| format!("?{} AS {c}", i + 1)).collect::<Vec<_>>().join(", ");
        let mut decode = self.conn.prepare(&format!("{columns} FROM (SELECT {aliased})"))?;
        let mut trashed = Vec::new();
        for (deleted_at, json) in rows {
            let snapshot = Snapshot::from_json(&json)?;
            let Some(row) = snapshot.rows.first() else { continue };
            let node = decode.query_row(params_from_iter(padded(row)), row_to_node)?;
            trashed.push(Trashed { node, deleted_at });
        }
        Ok(trashed)
    }

    /// Brings `id` back from the trash with the edges it had to nodes that
    /// are still there. A node whose board is gone comes back on `fallback`.
    pub fn untrash(&self, id: &NodeId, fallback: &BoardId) -> Result<Node> {
        let json: String = self
            .conn
            .query_row("SELECT snapshot FROM trash WHERE id = ?1", [&id.0], |r| r.get(0))
            .optional()?
            .with_context(|| format!("node {id} is not in the trash"))?;
        let mut snapshot = Snapshot::from_json(&json)?;
        if let Some(board) = snapshot.board()
            && !self.board_exists(&board)?
        {
            for row in &mut snapshot.rows {
                row[2] = Value::Text(fallback.0.clone());
            }
        }
        self.restore(&snapshot)?;
        self.node(id)?.with_context(|| format!("node {id} did not come back"))
    }

    /// Idempotent: connecting twice updates the label. Both nodes must be on
    /// the same board. A mention edge between them becomes an ordinary one.
    pub fn connect(&self, from: &NodeId, to: &NodeId, label: Option<&str>) -> Result<()> {
        if from == to {
            bail!("cannot connect a node to itself");
        }
        let boards: Vec<String> = {
            let mut stmt = self.conn.prepare("SELECT board FROM nodes WHERE id IN (?1, ?2)")?;
            stmt.query_map(params![from.0, to.0], |r| r.get(0))?.collect::<Result<_, _>>()?
        };
        match boards.as_slice() {
            [a, b] if a == b => {}
            [_, _] => bail!("cannot connect nodes on different boards"),
            _ => bail!("node not found"),
        }
        let label = label.map(str::trim).filter(|l| !l.is_empty());
        self.conn.execute(
            "INSERT INTO edges (src, dst, label, mention) VALUES (?1, ?2, ?3, 0) \
             ON CONFLICT (src, dst) DO UPDATE SET label = excluded.label, mention = 0",
            params![from.0, to.0, label],
        )?;
        Ok(())
    }

    pub fn disconnect(&self, from: &NodeId, to: &NodeId) -> Result<()> {
        self.conn.execute(
            "DELETE FROM edges WHERE (src = ?1 AND dst = ?2) OR (src = ?2 AND dst = ?1)",
            params![from.0, to.0],
        )?;
        Ok(())
    }

    /// Re-queues a capture (e.g. the user hit "retry"). Pasted images have no source to redo.
    pub fn recapture(&self, id: &NodeId) -> Result<()> {
        let n = self.conn.execute(
            "UPDATE nodes SET shot_state = 'pending', shot_detail = NULL, shot_claimed_at = NULL \
             WHERE id = ?1 AND source IS NOT NULL AND kind IN ('link','image','file')",
            [&id.0],
        )?;
        ensure_found(n, id)
    }

    /// Atomically claims one pending (or stale) capture. Safe with many workers in
    /// many processes: the UPDATE is the compare-and-swap.
    pub fn claim_capture(&self) -> Result<Option<(NodeId, Job)>> {
        let t = now();
        let claimed: Option<(String, String, String)> = self
            .conn
            .query_row(
                "UPDATE nodes SET shot_state = 'capturing', shot_claimed_at = ?1 \
                 WHERE id = (SELECT id FROM nodes WHERE kind IN ('link','image','file') \
                   AND source IS NOT NULL AND \
                   (shot_state = 'pending' OR (shot_state = 'capturing' AND shot_claimed_at < ?2)) \
                   ORDER BY created_at LIMIT 1) \
                 RETURNING id, kind, source",
                params![t, t - CLAIM_TIMEOUT_SECS],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        claimed
            .map(|(id, kind, source)| {
                let job = match kind.as_str() {
                    "link" => Job::Screenshot(source),
                    "image" => Job::Download(source),
                    _ => Job::Thumbnail(PathBuf::from(source)),
                };
                Ok((NodeId(id), job))
            })
            .transpose()
    }

    /// `Ok(None)` is a capture that has no picture to show: the node ends
    /// `NoPicture`. `title` replaces the placeholder (the host) only if the
    /// user has not renamed it. `content` replaces the readable text only when
    /// there is some, so a retry that finds none keeps what an earlier one read.
    pub fn finish_capture(
        &self,
        id: &NodeId,
        result: std::result::Result<Option<PathBuf>, String>,
        title: Option<&str>,
        content: Option<&str>,
    ) -> Result<()> {
        let shot = result.and_then(|picture| {
            let Some(path) = picture else { return Ok(None) };
            let aspect = imagesize::size(&path).ok().and_then(aspect_of);
            aspect.map(|a| Some((path, a))).ok_or_else(|| "not a readable image".to_owned())
        });
        let (state, detail, aspect) = match shot {
            Ok(Some((p, aspect))) => ("ready", Some(p.to_string_lossy().into_owned()), Some(aspect)),
            Ok(None) => ("no_picture", None, None),
            Err(e) => ("failed", Some(e), None),
        };
        self.conn.execute(
            "UPDATE nodes SET shot_state = ?2, shot_detail = ?3, aspect = ?6, shot_claimed_at = NULL, \
             updated_at = ?5, content = COALESCE(?7, content), \
             title = CASE WHEN title_is_placeholder AND ?4 IS NOT NULL THEN ?4 ELSE title END, \
             title_is_placeholder = title_is_placeholder AND ?4 IS NULL \
             WHERE id = ?1 AND shot_state = 'capturing'",
            params![id.0, state, detail, title, now(), aspect, content],
        )?;
        Ok(())
    }

    /// Records whether the link at `id` serves a PDF.
    pub fn set_pdf(&self, id: &NodeId, pdf: bool) -> Result<()> {
        let n = self.conn.execute("UPDATE nodes SET pdf = ?2 WHERE id = ?1", params![id.0, pdf])?;
        ensure_found(n, id)
    }

    /// Top-left for a new node of `size` beside `anchor`, clear of every stored node.
    pub fn free_spot_near(&self, anchor: &NodeId, size: (f32, f32)) -> Result<(f32, f32)> {
        let anchor = self.node(anchor)?.with_context(|| format!("node {anchor} not found"))?;
        let mut stmt = self.conn.prepare("SELECT x, y, w, h FROM nodes WHERE board = ?1")?;
        let occupied: Vec<Rect> = stmt
            .query_map([&anchor.board.0], |r| Ok(Rect { x: r.get(0)?, y: r.get(1)?, w: r.get(2)?, h: r.get(3)? }))?
            .collect::<Result<_, _>>()?;
        Ok(crate::free_spot_near(&occupied, anchor.rect, size))
    }

    /// Below the lowest node, aligned with the leftmost one: new nodes never cover old ones.
    fn free_spot(&self) -> Result<(f32, f32)> {
        let (min_x, max_y): (Option<f64>, Option<f64>) =
            self.conn.query_row("SELECT MIN(x), MAX(y + h) FROM nodes WHERE board = ?1", [&self.board.0], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?;
        Ok(match (min_x, max_y) {
            (Some(x), Some(y)) => (x as f32, y as f32 + 40.0),
            _ => (0.0, 0.0),
        })
    }
}

const SELECT_NODE: &str = "SELECT id, kind, title, body, source, x, y, w, h, shot_state, shot_detail, \
                           aspect, created_at, updated_at, board, cover, origin, content, pdf, form, color FROM nodes";

fn row_to_edge(r: &Row) -> rusqlite::Result<Edge> {
    Ok(Edge { from: NodeId(r.get(0)?), to: NodeId(r.get(1)?), label: r.get(2)?, mention: r.get(3)? })
}

fn row_to_node(r: &Row) -> rusqlite::Result<Node> {
    let kind: String = r.get(1)?;
    let kind = match kind.as_str() {
        "note" => NodeKind::Note,
        "link" => NodeKind::Link { url: r.get(4)?, shot: shot_of(r)? },
        "image" => NodeKind::Image { url: r.get(4)?, shot: shot_of(r)? },
        "file" => NodeKind::File { path: PathBuf::from(r.get::<_, String>(4)?), shot: shot_of(r)? },
        "group" => NodeKind::Group,
        "shape" => NodeKind::Shape { form: parsed(r, 19, "form", Form::parse)?.expect("a shape row has a form") },
        other => {
            let error = format!("unknown node kind {other:?}").into();
            return Err(rusqlite::Error::FromSqlConversionFailure(1, rusqlite::types::Type::Text, error));
        }
    };
    Ok(Node {
        id: NodeId(r.get(0)?),
        board: BoardId(r.get(14)?),
        kind,
        title: r.get(2)?,
        body: r.get(3)?,
        rect: Rect { x: r.get(5)?, y: r.get(6)?, w: r.get(7)?, h: r.get(8)? },
        created_at: r.get(12)?,
        updated_at: r.get(13)?,
        cover: r.get::<_, Option<String>>(15)?.map(PathBuf::from),
        origin: match r.get::<_, String>(16)?.as_str() {
            "claude" => Origin::Claude,
            _ => Origin::User,
        },
        content: r.get(17)?,
        pdf: r.get(18)?,
        color: parsed(r, 20, "color", Hue::parse)?,
    })
}

/// A nullable text column read through `parse`; a value it does not know is an error.
fn parsed<T>(r: &Row, at: usize, what: &str, parse: fn(&str) -> Option<T>) -> rusqlite::Result<Option<T>> {
    let Some(text) = r.get::<_, Option<String>>(at)? else { return Ok(None) };
    parse(&text).map(Some).ok_or_else(|| {
        let error = format!("unknown {what} {text:?}").into();
        rusqlite::Error::FromSqlConversionFailure(at, rusqlite::types::Type::Text, error)
    })
}

fn shot_of(r: &Row) -> rusqlite::Result<Shot> {
    let state: Option<String> = r.get(9)?;
    let detail: Option<String> = r.get(10)?;
    let aspect: Option<f32> = r.get(11)?;
    Ok(match (state.as_deref(), detail, aspect) {
        (Some("ready"), Some(path), Some(aspect)) => Shot::Ready { path: PathBuf::from(path), aspect },
        (Some("ready"), ..) => {
            let error = "ready shot without a path or aspect".into();
            return Err(rusqlite::Error::FromSqlConversionFailure(9, rusqlite::types::Type::Text, error));
        }
        (Some("failed"), detail, _) => Shot::Failed { error: detail.unwrap_or_default() },
        (Some("no_picture"), ..) => Shot::NoPicture,
        (Some("capturing"), ..) => Shot::Capturing,
        _ => Shot::Pending,
    })
}

pub(crate) fn aspect_of(size: imagesize::ImageSize) -> Option<f32> {
    (size.width > 0 && size.height > 0).then(|| size.width as f32 / size.height as f32)
}

fn clean_ext(ext: &str) -> Result<String> {
    let ext = ext.trim_start_matches('.').to_ascii_lowercase();
    if ext.is_empty() || ext.len() > 5 || !ext.chars().all(|c| c.is_ascii_alphanumeric()) {
        bail!("not an image extension: {ext:?}");
    }
    Ok(ext)
}

fn ensure_found(rows: usize, id: &NodeId) -> Result<()> {
    if rows == 0 {
        bail!("node {id} not found");
    }
    Ok(())
}

fn normalize_url(url: &str) -> Result<String> {
    let url = url.trim();
    if url.is_empty() || url.contains(char::is_whitespace) {
        bail!("not a url: {url:?}");
    }
    Ok(if url.starts_with("http://") || url.starts_with("https://") {
        url.to_owned()
    } else {
        format!("https://{url}")
    })
}

fn host_of(url: &str) -> String {
    url.trim_start_matches("https://")
        .trim_start_matches("http://")
        .split('/')
        .next()
        .unwrap_or(url)
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(dir.path()).unwrap();
        (dir, s)
    }

    #[test]
    fn a_cover_is_copied_in_as_the_notes_own_and_undo_brings_back_the_old_one() {
        let (d, s) = store();
        let note = s.create_note("Book", "", None).unwrap();
        assert_eq!(note.cover, None);
        let picked = d.path().join("cover.png");
        std::fs::write(&picked, crate::test_support::png(300, 450)).unwrap();
        let before = s.snapshot(std::slice::from_ref(&note.id)).unwrap();

        s.set_cover(&note.id, Some(&picked)).unwrap();
        let cover = s.node(&note.id).unwrap().unwrap().cover.expect("a cover");
        assert!(cover.starts_with(d.path().join("shots")), "copied into shots: {cover:?}");
        assert!(cover.file_name().unwrap().to_string_lossy().starts_with(&note.id.0), "owned by the note");
        assert_eq!(std::fs::read(&cover).unwrap(), std::fs::read(&picked).unwrap());

        s.set_cover(&note.id, None).unwrap();
        assert_eq!(s.node(&note.id).unwrap().unwrap().cover, None);
        assert!(cover.exists(), "kept for an undo");

        s.set_cover(&note.id, Some(&picked)).unwrap();
        s.restore(&before).unwrap();
        assert_eq!(s.node(&note.id).unwrap().unwrap().cover, None);
    }

    #[test]
    fn only_a_note_takes_a_cover() {
        let (d, s) = store();
        let link = s.create_link("example.com", None, "", None).unwrap();
        let picked = d.path().join("cover.png");
        std::fs::write(&picked, crate::test_support::png(10, 10)).unwrap();
        assert!(s.set_cover(&link.id, Some(&picked)).is_err());
    }

    #[test]
    fn notes_edges_and_cascade() {
        let (_d, s) = store();
        let a = s.create_note("Rust", "ownership", None).unwrap();
        let b = s.create_note("GPUI", "", None).unwrap();
        assert_eq!(b.rect.y, a.rect.y + a.rect.h + 40.0);
        s.connect(&a.id, &b.id, Some("uses")).unwrap();
        s.connect(&a.id, &b.id, Some("built with")).unwrap();
        let g = s.graph().unwrap();
        assert_eq!(g.edges, vec![Edge { from: a.id.clone(), to: b.id.clone(), label: Some("built with".into()), mention: false }]);
        s.delete_node(&b.id).unwrap();
        assert!(s.graph().unwrap().edges.is_empty());
        assert_eq!(s.search("owner", 10).unwrap()[0].node.title, "Rust");
    }

    #[test]
    fn capture_claim_is_exclusive_and_renames_placeholder_title() {
        let (d, s) = store();
        let other = Store::open(d.path()).unwrap();
        let link = s.create_link("example.com/page", None, "", None).unwrap();
        assert_eq!(link.title, "example.com");
        assert_eq!(s.claim_capture().unwrap(), Some((link.id.clone(), Job::Screenshot("https://example.com/page".into()))));
        assert_eq!(other.claim_capture().unwrap(), None);
        let png = d.path().join("page.png");
        std::fs::write(&png, crate::test_support::png(1280, 800)).unwrap();
        s.finish_capture(&link.id, Ok(Some(png.clone())), Some("Example Domain"), None).unwrap();
        let n = other.node(&link.id).unwrap().unwrap();
        assert_eq!(n.title, "Example Domain");
        assert_eq!(n.kind, NodeKind::Link { url: "https://example.com/page".into(), shot: Shot::Ready { path: png, aspect: 1.6 } });
    }

    #[test]
    fn data_version_sees_foreign_commits() {
        let (d, s) = store();
        let other = Store::open(d.path()).unwrap();
        let v = s.data_version().unwrap();
        other.create_note("from mcp", "", None).unwrap();
        assert_ne!(s.data_version().unwrap(), v);
    }

    const V0_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS nodes (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL CHECK (kind IN ('note','link')),
    title TEXT NOT NULL DEFAULT '',
    title_is_placeholder INTEGER NOT NULL DEFAULT 0,
    body TEXT NOT NULL DEFAULT '',
    url TEXT,
    x REAL NOT NULL, y REAL NOT NULL, w REAL NOT NULL, h REAL NOT NULL,
    shot_state TEXT CHECK (shot_state IN ('pending','capturing','ready','failed')),
    shot_detail TEXT,
    shot_claimed_at INTEGER,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS edges (
    src TEXT NOT NULL REFERENCES nodes(id) ON DELETE CASCADE,
    dst TEXT NOT NULL REFERENCES nodes(id) ON DELETE CASCADE,
    label TEXT,
    PRIMARY KEY (src, dst)
);
INSERT INTO nodes (id, kind, title, body, x, y, w, h, created_at, updated_at)
    VALUES ('n1', 'note', 'Rust', 'ownership', 0, 0, 280, 180, 1, 1);
INSERT INTO nodes (id, kind, title, url, x, y, w, h, shot_state, shot_detail, created_at, updated_at)
    VALUES ('l1', 'link', 'Docs', 'https://docs.rs/gpui', 400, 0, 320, 260, 'ready', '/shots/l1.png', 2, 2);
INSERT INTO edges (src, dst, label) VALUES ('n1', 'l1', 'reads');
";

    #[test]
    fn a_v0_database_migrates_once_and_keeps_its_nodes_and_edges() {
        let dir = tempfile::tempdir().unwrap();
        let raw = Connection::open(dir.path().join("brain.db")).unwrap();
        raw.execute_batch(V0_SCHEMA).unwrap();
        drop(raw);

        let version = |s: &Store| s.conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap();
        let s = Store::open(dir.path()).unwrap();
        assert_eq!(version(&s), SCHEMA_VERSION);
        let g = s.graph().unwrap();
        assert!(g.nodes.iter().all(|n| n.cover.is_none()), "no note had a cover");
        assert!(g.nodes.iter().all(|n| n.origin == Origin::User), "every old node is the user's");
        assert_eq!(g.nodes.len(), 2);
        assert_eq!(g.nodes[0].kind, NodeKind::Note);
        assert_eq!(g.nodes[0].body, "ownership");
        assert_eq!(
            g.nodes[1].kind,
            NodeKind::Link {
                url: "https://docs.rs/gpui".into(),
                shot: Shot::Ready { path: "/shots/l1.png".into(), aspect: 1.6 }
            }
        );
        assert_eq!(g.edges, vec![Edge { from: NodeId("n1".into()), to: NodeId("l1".into()), label: Some("reads".into()), mention: false }]);
        assert_eq!(s.boards().unwrap().iter().map(|b| b.name.as_str()).collect::<Vec<_>>(), [FIRST_BOARD]);
        assert_eq!(s.search("ownership", 5).unwrap()[0].node.id, NodeId("n1".into()), "the old text is searchable");

        // The foreign key still points at the rebuilt table.
        s.delete_node(&NodeId("l1".into())).unwrap();
        assert!(s.graph().unwrap().edges.is_empty());

        let again = Store::open(dir.path()).unwrap();
        assert_eq!(version(&again), SCHEMA_VERSION);
        assert_eq!(again.graph().unwrap().nodes.len(), 1);
    }

    #[test]
    fn a_v5_database_gains_page_text_and_the_no_picture_state_and_keeps_its_nodes() {
        let dir = tempfile::tempdir().unwrap();
        let mut raw = Connection::open(dir.path().join("brain.db")).unwrap();
        raw.execute_batch("PRAGMA foreign_keys=OFF").unwrap();
        let tx = raw.transaction().unwrap();
        for step in [migrate_to_v1, migrate_to_v2, migrate_to_v3, migrate_to_v4, migrate_to_v5] {
            step(&tx).unwrap();
        }
        tx.execute_batch(
            "CREATE VIRTUAL TABLE nodes_fts USING fts5(id UNINDEXED, title, body, source);
             INSERT INTO nodes (id, kind, board, title, body, source, x, y, w, h, shot_state, shot_detail, aspect, created_at, updated_at)
                 VALUES ('l1', 'link', (SELECT id FROM boards), 'Docs', 'my annotation', 'https://docs.rs/gpui', 0, 0, 320, 260, 'ready', '/shots/l1.png', 1.6, 1, 1);
             INSERT INTO nodes_fts (id, title, body, source) VALUES ('l1', 'Docs', 'my annotation', 'https://docs.rs/gpui');
             PRAGMA user_version = 5;",
        )
        .unwrap();
        tx.commit().unwrap();
        drop(raw);

        let s = Store::open(dir.path()).unwrap();
        assert_eq!(s.conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), SCHEMA_VERSION);
        let link = s.node(&NodeId("l1".into())).unwrap().unwrap();
        assert_eq!(link.content, None);
        assert_eq!(link.kind, NodeKind::Link { url: "https://docs.rs/gpui".into(), shot: Shot::Ready { path: "/shots/l1.png".into(), aspect: 1.6 } });
        assert_eq!(s.search("annotation", 5).unwrap()[0].node.id, link.id, "the old index was rebuilt");

        s.recapture(&link.id).unwrap();
        s.claim_capture().unwrap();
        s.finish_capture(&link.id, Ok(None), None, Some("ownership and borrowing")).unwrap();
        let link = s.node(&link.id).unwrap().unwrap();
        assert_eq!(link.kind, NodeKind::Link { url: "https://docs.rs/gpui".into(), shot: Shot::NoPicture });
        assert_eq!(s.search("borrowing", 5).unwrap()[0].node.id, link.id);
    }

    #[test]
    fn page_text_is_searched_snapshotted_and_kept_by_a_retry_that_finds_none() {
        let (_d, s) = store();
        let link = s.create_link("https://example.com/post", Some("Post"), "", None).unwrap();
        s.claim_capture().unwrap();
        s.finish_capture(&link.id, Err("boom".into()), None, Some("Zebras graze at dusk")).unwrap();
        let hit = &s.search("zebra", 5).unwrap()[0];
        assert_eq!(hit.node.id, link.id);
        assert_eq!(hit.snippet, format!("{MATCH_START}Zebras{MATCH_END} graze at dusk"));

        let before = s.snapshot(std::slice::from_ref(&link.id)).unwrap();
        s.recapture(&link.id).unwrap();
        s.claim_capture().unwrap();
        s.finish_capture(&link.id, Err("boom".into()), None, None).unwrap();
        assert_eq!(s.node(&link.id).unwrap().unwrap().content.as_deref(), Some("Zebras graze at dusk"));

        s.delete_node(&link.id).unwrap();
        assert!(s.search("zebra", 5).unwrap().is_empty());
        s.restore(&before).unwrap();
        assert_eq!(s.node(&link.id).unwrap().unwrap().content.as_deref(), Some("Zebras graze at dusk"));
        assert_eq!(s.search("zebra", 5).unwrap()[0].node.id, link.id);
    }

    #[test]
    fn a_v4_database_gains_an_empty_activity_log_and_keeps_its_nodes() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(dir.path()).unwrap();
        let note = s.create_note("Kept", "", None).unwrap();
        s.conn.execute_batch("DROP TABLE activity; PRAGMA user_version = 4;").unwrap();
        drop(s);

        let s = Store::open(dir.path()).unwrap();
        assert_eq!(s.conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), SCHEMA_VERSION);
        assert_eq!(s.graph().unwrap().nodes, vec![note]);
        assert_eq!(s.last_activity_seq().unwrap(), 0);
        assert_eq!(s.recent_activity(10).unwrap(), vec![]);
    }

    #[test]
    fn a_view_keeps_its_name_when_saved_over_and_goes_with_its_board() {
        let (_dir, mut s) = store();
        let board = s.board().clone();
        let at = |slot, name: &str, x| View { slot, name: name.into(), x, y: 20., zoom: 0.5 };
        s.save_view(&board, &at(2, " Overview ", 10.)).unwrap();
        s.save_view(&board, &at(1, "Start", 0.)).unwrap();
        s.save_view(&board, &at(2, "ignored", 99.)).unwrap();
        assert_eq!(s.views(&board).unwrap(), vec![at(1, "Start", 0.), at(2, "Overview", 99.)]);

        s.rename_view(&board, 1, "Intro").unwrap();
        s.delete_view(&board, 2).unwrap();
        assert_eq!(s.views(&board).unwrap(), vec![at(1, "Intro", 0.)]);
        assert!(s.save_view(&board, &at(10, "Too far", 0.)).is_err());

        let other = s.create_board("Other").unwrap();
        s.save_view(&other.id, &at(1, "Elsewhere", 0.)).unwrap();
        s.delete_board(&other.id).unwrap();
        assert_eq!(s.conn.query_row("SELECT COUNT(*) FROM views", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
    }

    #[test]
    fn a_v6_database_gains_saved_views() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(dir.path()).unwrap();
        s.conn.execute_batch("DROP TABLE views; PRAGMA user_version = 6;").unwrap();
        drop(s);
        let s = Store::open(dir.path()).unwrap();
        assert_eq!(s.views(s.board()).unwrap(), vec![]);
    }

    #[test]
    fn a_database_from_a_newer_binary_opens_and_keeps_its_version() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(dir.path()).unwrap();
        s.conn.execute_batch(&format!("PRAGMA user_version = {};", SCHEMA_VERSION + 1)).unwrap();
        drop(s);

        let s = Store::open(dir.path()).unwrap();
        assert_eq!(s.conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), SCHEMA_VERSION + 1);
        assert_eq!(s.create_note("Still works", "", None).unwrap().title, "Still works");
    }

    #[test]
    fn a_snapshot_survives_json_with_every_kind_of_value() {
        let snapshot = Snapshot {
            ids: vec![NodeId("n1".into()), NodeId("gone".into())],
            rows: vec![vec![
                Value::Text("n1".into()),
                Value::Null,
                Value::Integer(-7),
                Value::Real(0.1),
                Value::Real(1e-7),
                Value::Blob(vec![0, 255]),
            ]],
            edges: vec![("n1".into(), "n2".into(), Some("reads “this”".into()), true), ("n2".into(), "n1".into(), None, false)],
        };
        let json = snapshot.to_json().unwrap();
        assert_eq!(
            json,
            r#"{"ids":["n1","gone"],"rows":[[{"Text":"n1"},"Null",{"Integer":-7},{"Real":0.1},{"Real":1e-7},{"Blob":[0,255]}]],"edges":[["n1","n2","reads “this”",true],["n2","n1",null,false]]}"#
        );
        assert_eq!(Snapshot::from_json(&json).unwrap(), snapshot);
    }

    #[test]
    fn activity_reads_back_in_order_and_its_before_undoes_the_change() {
        let (d, s) = store();
        let board = s.board().clone();
        let a = s.create_note("A", "", None).unwrap();
        let empty = s.snapshot(&[]).unwrap().with_absent([a.id.clone()]);
        let made = s.snapshot(std::slice::from_ref(&a.id)).unwrap();
        s.update_text(&a.id, Some("A2"), None).unwrap();
        let renamed = s.snapshot(std::slice::from_ref(&a.id)).unwrap();

        assert_eq!(s.last_activity_seq().unwrap(), 0);
        assert_eq!(s.log_activity(&board, "Created “A”", &empty, &made).unwrap(), 1);
        assert_eq!(s.log_activity(&board, "Edited “A2”", &made, &renamed).unwrap(), 2);
        assert_eq!(s.last_activity_seq().unwrap(), 2);

        let other = Store::open(d.path()).unwrap();
        let all = other.activity_after(0).unwrap();
        assert_eq!(all.iter().map(|a| (a.seq, a.summary.as_str())).collect::<Vec<_>>(), [(1, "Created “A”"), (2, "Edited “A2”")]);
        assert_eq!(all[0].board, board);
        assert!(all[0].at > 1_600_000_000_000, "unix milliseconds");
        assert_eq!((&all[1].before, &all[1].after), (&made, &renamed));
        assert_eq!(other.activity_after(1).unwrap().iter().map(|a| a.seq).collect::<Vec<_>>(), [2]);
        assert_eq!(other.recent_activity(5).unwrap().iter().map(|a| a.seq).collect::<Vec<_>>(), [2, 1]);
        assert_eq!(other.recent_activity(1).unwrap().iter().map(|a| a.seq).collect::<Vec<_>>(), [2]);

        other.restore(&all[1].before).unwrap();
        assert_eq!(s.node(&a.id).unwrap().unwrap().title, "A");
        other.restore(&all[0].before).unwrap();
        assert_eq!(s.node(&a.id).unwrap(), None);
    }

    #[test]
    fn the_activity_log_keeps_the_newest_200() {
        let (_d, s) = store();
        let board = s.board().clone();
        let nothing = s.snapshot(&[]).unwrap();
        for _ in 0..203 {
            s.log_activity(&board, "Edited “A”", &nothing, &nothing).unwrap();
        }
        let kept = s.activity_after(0).unwrap();
        assert_eq!((kept.len(), kept[0].seq, kept[199].seq), (200, 4, 203));
        assert_eq!(s.last_activity_seq().unwrap(), 203);
    }

    #[test]
    fn origin_defaults_to_user_survives_undo_and_redo_of_a_delete() {
        let (_d, s) = store();
        let mine = s.create_note("Mine", "", None).unwrap();
        let theirs = s.create_note("Theirs", "", None).unwrap();
        assert_eq!(mine.origin, Origin::User);
        assert_eq!(s.set_origin(&theirs.id, Origin::Claude).unwrap().origin, Origin::Claude);
        let ids = [mine.id.clone(), theirs.id.clone()];
        let before = s.snapshot(&ids).unwrap();
        s.delete_node(&theirs.id).unwrap();
        s.restore(&before).unwrap();
        assert_eq!(s.node(&theirs.id).unwrap().unwrap().origin, Origin::Claude);
        assert_eq!(s.node(&mine.id).unwrap().unwrap().origin, Origin::User);
    }

    #[test]
    fn a_fresh_database_starts_at_the_latest_version_with_one_board() {
        let (_d, s) = store();
        assert_eq!(s.conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), SCHEMA_VERSION);
        assert_eq!(s.boards().unwrap().len(), 1);
    }

    #[test]
    fn a_pasted_image_is_copied_ready_with_its_aspect_and_deleted_with_its_node() {
        let (d, s) = store();
        let n = s.create_image(&crate::test_support::png(2, 1), "PNG", Some((10.0, 20.0))).unwrap();
        let path = d.path().join("shots").join(format!("{}.png", n.id));
        assert_eq!(n.kind, NodeKind::Image { url: None, shot: Shot::Ready { path: path.clone(), aspect: 2.0 } });
        assert_eq!(n.rect, Rect { x: 10.0, y: 20.0, w: 320.0, h: 160.0 });
        assert!(path.exists());
        assert_eq!(s.claim_capture().unwrap(), None);

        s.delete_node(&n.id).unwrap();
        assert_eq!(s.purge_orphan_shots().unwrap(), 0);
        assert!(path.exists(), "kept while the node is in the trash");
        s.conn.execute("UPDATE trash SET deleted_at = 0", []).unwrap();
        assert_eq!(s.purge_orphan_shots().unwrap(), 1);
        assert!(!path.exists());
    }

    #[test]
    fn bytes_that_are_not_an_image_are_refused_and_leave_nothing_behind() {
        let (d, s) = store();
        assert!(s.create_image(b"hello", "png", None).is_err());
        assert!(s.create_image(&crate::test_support::png(2, 1), "p/g", None).is_err());
        assert!(s.graph().unwrap().nodes.is_empty());
        assert_eq!(std::fs::read_dir(d.path().join("shots")).unwrap().count(), 0);
    }

    #[test]
    fn an_image_url_and_a_file_queue_the_job_their_kind_needs() {
        let (d, s) = store();
        let image = s.create_image_url("example.com/cat.png", None).unwrap();
        assert_eq!(image.kind, NodeKind::Image { url: Some("https://example.com/cat.png".into()), shot: Shot::Pending });
        let doc = d.path().join("notes.pdf");
        std::fs::write(&doc, "%PDF").unwrap();
        let file = s.create_file(&doc, None).unwrap();
        assert_eq!(file.title, "notes.pdf");
        assert_eq!(file.kind, NodeKind::File { path: doc.clone(), shot: Shot::Pending });

        assert_eq!(s.claim_capture().unwrap(), Some((image.id.clone(), Job::Download("https://example.com/cat.png".into()))));
        assert_eq!(s.claim_capture().unwrap(), Some((file.id.clone(), Job::Thumbnail(doc))));
        assert_eq!(s.claim_capture().unwrap(), None);
    }

    #[test]
    fn deleting_a_file_node_leaves_the_file_and_removes_its_thumbnail() {
        let (d, s) = store();
        let doc = d.path().join("keep.txt");
        std::fs::write(&doc, "mine").unwrap();
        let file = s.create_file(&doc, None).unwrap();
        s.claim_capture().unwrap();
        let thumb = s.shot_path(&file.id, "png");
        std::fs::write(&thumb, crate::test_support::png(4, 3)).unwrap();
        s.finish_capture(&file.id, Ok(Some(thumb.clone())), None, None).unwrap();
        assert_eq!(s.node(&file.id).unwrap().unwrap().kind, NodeKind::File { path: doc.clone(), shot: Shot::Ready { path: thumb.clone(), aspect: 4.0 / 3.0 } });

        s.delete_node(&file.id).unwrap();
        s.conn.execute("UPDATE trash SET deleted_at = 0", []).unwrap();
        s.purge_orphan_shots().unwrap();
        assert_eq!(std::fs::read_to_string(&doc).unwrap(), "mine");
        assert!(!thumb.exists());
    }

    fn trashed_ids(s: &Store) -> Vec<NodeId> {
        s.trash().unwrap().into_iter().map(|t| t.node.id).collect()
    }

    #[test]
    fn a_deleted_node_waits_in_the_trash_and_comes_back_with_its_edges() {
        let (_d, s) = store();
        let a = s.create_note("A", "body", None).unwrap();
        let b = s.create_note("B", "", None).unwrap();
        s.connect(&a.id, &b.id, Some("why")).unwrap();
        s.delete_node(&a.id).unwrap();

        let trash = s.trash().unwrap();
        assert_eq!(trash.len(), 1);
        assert_eq!((trash[0].node.title.as_str(), trash[0].node.body.as_str(), trash[0].node.rect), ("A", "body", a.rect));
        assert!(s.graph().unwrap().edges.is_empty());

        let back = s.untrash(&a.id, s.board()).unwrap();
        assert_eq!(back, s.node(&a.id).unwrap().unwrap());
        assert_eq!(s.graph().unwrap().edges[0].label.as_deref(), Some("why"));
        assert!(trashed_ids(&s).is_empty());
        assert!(s.untrash(&a.id, s.board()).is_err(), "it is no longer there");
    }

    #[test]
    fn an_empty_note_is_deleted_outright() {
        let (_d, s) = store();
        let blank = s.create_note(" ", "\n", None).unwrap();
        s.delete_node(&blank.id).unwrap();
        assert!(trashed_ids(&s).is_empty());
    }

    #[test]
    fn undo_takes_a_node_out_of_the_trash_and_redo_puts_it_back() {
        let (_d, s) = store();
        let n = s.create_note("Keep", "", None).unwrap();
        let before = s.snapshot(std::slice::from_ref(&n.id)).unwrap();
        s.delete_node(&n.id).unwrap();
        let after = s.snapshot(std::slice::from_ref(&n.id)).unwrap();

        s.restore(&before).unwrap();
        assert!(trashed_ids(&s).is_empty());
        s.restore(&after).unwrap();
        assert_eq!(trashed_ids(&s), [n.id.clone()], "a redone delete is as safe as the first");
    }

    #[test]
    fn a_deleted_board_s_nodes_go_to_the_trash_and_come_back_on_another_board() {
        let (_d, mut s) = store();
        let first = s.board().clone();
        let doomed = s.create_board("Doomed").unwrap();
        s.use_board(&doomed.id).unwrap();
        let n = s.create_note("Stranded", "", None).unwrap();
        s.delete_board(&doomed.id).unwrap();

        let trash = s.trash().unwrap();
        assert_eq!((trash.len(), &trash[0].node.board), (1, &doomed.id));
        assert_eq!(s.untrash(&n.id, &first).unwrap().board, first);
    }

    #[test]
    fn the_trash_forgets_after_thirty_days_and_its_pictures_go_with_it() {
        let (_d, s) = store();
        let n = s.create_image(&crate::test_support::png(4, 3), "png", None).unwrap();
        let old = s.create_image(&crate::test_support::png(4, 3), "png", None).unwrap();
        s.delete_node(&n.id).unwrap();
        s.delete_node(&old.id).unwrap();
        let long_ago = now() - TRASH_DAYS * 86_400 - 1;
        s.conn.execute("UPDATE trash SET deleted_at = ?1 WHERE id = ?2", params![long_ago, old.id.0]).unwrap();

        assert_eq!(s.purge_orphan_shots().unwrap(), 1);
        assert_eq!(trashed_ids(&s), [n.id.clone()]);
        assert!(s.shot_path(&n.id, "png").exists(), "a picture in the trash is kept");
        assert!(!s.shot_path(&old.id, "png").exists());
    }

    #[test]
    fn a_backup_is_made_once_a_day_and_only_the_newest_are_kept() {
        let (_d, s) = store();
        s.create_note("Saved", "", None).unwrap();
        let dir = s.backups_dir();
        std::fs::create_dir_all(&dir).unwrap();
        for day in 1..=BACKUP_DAYS {
            std::fs::write(dir.join(format!("brain-2000-01-{day:02}.db")), "old").unwrap();
        }

        let copy = s.back_up().unwrap().expect("none yet today");
        assert_eq!(s.back_up().unwrap(), None, "one a day");
        let (y, m, d) = civil(now().div_euclid(86_400));
        assert_eq!(copy.file_name().unwrap().to_string_lossy(), format!("brain-{y:04}-{m:02}-{d:02}.db"));
        let kept: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        assert_eq!(kept.len(), BACKUP_DAYS);
        assert!(!kept.contains(&"brain-2000-01-01.db".to_owned()), "the oldest went");

        let restored = tempfile::tempdir().unwrap();
        std::fs::copy(&copy, restored.path().join("brain.db")).unwrap();
        let titles: Vec<String> = Store::open(restored.path()).unwrap().graph().unwrap().nodes.into_iter().map(|n| n.title).collect();
        assert_eq!(titles, ["Saved"]);
    }

    #[test]
    fn civil_dates_match_known_days() {
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil(11_016), (2000, 2, 29));
        assert_eq!(civil(20_796), (2026, 12, 9));
    }

    #[test]
    fn a_moved_file_is_relinked_renamed_only_if_its_title_was_the_name_and_captured_again() {
        let (d, s) = store();
        let (old, new) = (d.path().join("draft.txt"), d.path().join("final.txt"));
        std::fs::write(&old, "words").unwrap();
        let file = s.create_file(&old, None).unwrap();
        s.claim_capture().unwrap();
        s.finish_capture(&file.id, Ok(None), None, Some("words")).unwrap();
        std::fs::rename(&old, &new).unwrap();

        assert!(s.relink_file(&file.id, &old).is_err(), "the old path is gone");
        s.relink_file(&file.id, &new).unwrap();
        let node = s.node(&file.id).unwrap().unwrap();
        assert_eq!((node.title.as_str(), node.content), ("final.txt", None));
        assert_eq!(node.kind, NodeKind::File { path: new.clone(), shot: Shot::Pending });

        s.update_text(&file.id, Some("Contract"), None).unwrap();
        let moved = d.path().join("moved.txt");
        std::fs::rename(&new, &moved).unwrap();
        s.relink_file(&file.id, &moved).unwrap();
        assert_eq!(s.node(&file.id).unwrap().unwrap().title, "Contract");

        let note = s.create_note("n", "", None).unwrap();
        assert!(s.relink_file(&note.id, &moved).is_err(), "a note points at nothing");
    }

    #[test]
    fn a_file_that_does_not_exist_is_refused() {
        let (d, s) = store();
        assert!(s.create_file(&d.path().join("missing.pdf"), None).is_err());
    }

    #[test]
    fn a_capture_that_is_not_an_image_fails_the_node() {
        let (d, s) = store();
        let image = s.create_image_url("https://example.com/cat.png", None).unwrap();
        s.claim_capture().unwrap();
        let html = d.path().join("shots").join("oops.png");
        std::fs::write(&html, "<html>").unwrap();
        s.finish_capture(&image.id, Ok(Some(html)), None, None).unwrap();
        let NodeKind::Image { shot, .. } = s.node(&image.id).unwrap().unwrap().kind else { panic!() };
        assert_eq!(shot, Shot::Failed { error: "not a readable image".into() });
    }

    #[test]
    fn a_group_is_a_bare_frame_and_search_matches_a_files_path() {
        let (d, s) = store();
        let rect = Rect { x: 1.0, y: 2.0, w: 500.0, h: 300.0 };
        let g = s.create_group("Plans", rect).unwrap();
        assert_eq!((g.kind, g.title, g.rect), (NodeKind::Group, "Plans".to_owned(), rect));
        let doc = d.path().join("budget.xlsx");
        std::fs::write(&doc, "x").unwrap();
        let file = s.create_file(&doc, None).unwrap();
        assert_eq!(s.search("budget", 10).unwrap()[0].node.id, file.id);
    }

    #[test]
    fn an_unknown_kind_in_a_row_is_an_error_not_a_note() {
        let (d, s) = store();
        let raw = Connection::open(d.path().join("brain.db")).unwrap();
        raw.execute(
            "PRAGMA ignore_check_constraints = ON;",
            [],
        )
        .unwrap();
        raw.execute(
            "INSERT INTO nodes (id, kind, board, x, y, w, h, created_at, updated_at) VALUES ('z', 'hologram', ?1, 0, 0, 1, 1, 1, 1)",
            [&s.board().0],
        )
        .unwrap();
        let err = s.graph().unwrap_err().to_string();
        assert!(err.contains("unknown node kind \"hologram\""), "{err}");
    }

    #[test]
    fn a_board_sees_only_its_own_nodes_and_edges_and_new_nodes_land_on_it() {
        let (d, mut s) = store();
        let first = s.board().clone();
        let a = s.create_note("A", "", None).unwrap();
        let b = s.create_note("B", "", None).unwrap();
        s.connect(&a.id, &b.id, None).unwrap();

        let second = s.create_board("Trips").unwrap();
        s.set_active_board(&second.id).unwrap();
        assert!(s.graph().unwrap().nodes.is_empty());
        let c = s.create_note("C", "", None).unwrap();
        assert_eq!((c.board.clone(), c.rect.y), (second.id.clone(), 0.0), "free space is per board");
        assert!(s.connect(&a.id, &c.id, None).unwrap_err().to_string().contains("different boards"));
        assert_eq!(s.search("A", 5).unwrap()[0].node.board, first, "search spans every board");

        assert_eq!(Store::open(d.path()).unwrap().board(), &second.id);

        s.use_board(&first).unwrap();
        let g = s.graph().unwrap();
        assert_eq!((g.nodes.len(), g.edges.len()), (2, 1));
    }

    #[test]
    fn deleting_a_board_takes_its_nodes_and_never_the_last_board() {
        let (d, mut s) = store();
        let first = s.board().clone();
        let doomed = s.create_board("Scratch").unwrap();
        s.set_active_board(&doomed.id).unwrap();
        let n = s.create_note("gone", "", None).unwrap();
        assert_eq!(s.board_size(&doomed.id).unwrap(), 1);

        s.delete_board(&doomed.id).unwrap();
        assert_eq!(s.board(), &first);
        assert_eq!(Store::open(d.path()).unwrap().board(), &first, "the active board moved too");
        assert_eq!(s.node(&n.id).unwrap(), None);
        assert!(s.search("gone", 5).unwrap().is_empty());
        assert!(s.delete_board(&first).is_err());
        s.rename_board(&first, "  Home ").unwrap();
        assert_eq!(s.boards().unwrap()[0].name, "Home");
    }

    #[test]
    fn the_inbox_is_hidden_from_boards_and_cannot_be_deleted_or_opened() {
        let (d, mut s) = store();
        let inbox = BoardId::inbox();
        assert!(s.boards().unwrap().iter().all(|b| !b.id.is_inbox()));
        assert!(s.delete_board(&inbox).is_err());
        assert!(s.set_active_board(&inbox).is_err());
        assert!(s.rename_board(&inbox, "Elsewhere").is_err());
        assert_eq!(s.boards().unwrap().len(), 1);
        let only = s.board().clone();
        assert!(s.delete_board(&only).is_err(), "the inbox is not a spare board");

        s.conn.execute("UPDATE meta SET value = 'inbox' WHERE key = 'active_board'", []).unwrap();
        assert_eq!(Store::open(d.path()).unwrap().board(), &only);
    }

    #[test]
    fn the_inbox_lists_newest_first_and_leaves_boards_alone() {
        let (_d, mut s) = store();
        let home = s.board().clone();
        s.use_board(&BoardId::inbox()).unwrap();
        let a = s.create_note("A", "", None).unwrap();
        let b = s.create_note("B", "", None).unwrap();
        s.use_board(&home).unwrap();
        assert_eq!(s.inbox().unwrap().iter().map(|n| n.id.clone()).collect::<Vec<_>>(), [b.id, a.id]);
        assert!(s.graph().unwrap().nodes.is_empty());
    }

    #[test]
    fn placing_moves_a_node_to_the_board_and_links_its_mentions_there() {
        let (_d, mut s) = store();
        let home = s.board().clone();
        let rust = s.create_note("Rust", "", Some((10.0, 20.0))).unwrap();
        s.use_board(&BoardId::inbox()).unwrap();
        let note = s.create_note("Plan", "Learn [[rust]]", None).unwrap();
        s.use_board(&home).unwrap();

        let placed = s.place(&note.id, &home, (300.0, 400.0)).unwrap();
        assert_eq!((placed.board.clone(), placed.rect.x, placed.rect.y), (home.clone(), 300.0, 400.0));
        assert!(s.inbox().unwrap().is_empty());
        let edges = s.graph().unwrap().edges;
        assert_eq!((edges.len(), edges[0].from.clone(), edges[0].to.clone()), (1, note.id.clone(), rust.id));
        assert!(s.place(&note.id, &BoardId::inbox(), (0.0, 0.0)).is_err());
    }

    #[test]
    fn restoring_the_snapshot_of_a_placed_node_puts_it_back_in_the_inbox() {
        let (_d, mut s) = store();
        let home = s.board().clone();
        s.create_note("Rust", "", None).unwrap();
        s.use_board(&BoardId::inbox()).unwrap();
        let note = s.create_note("Plan", "Learn [[rust]]", None).unwrap();
        s.use_board(&home).unwrap();

        let before = s.snapshot(std::slice::from_ref(&note.id)).unwrap();
        s.place(&note.id, &home, (5.0, 5.0)).unwrap();
        let after = s.snapshot(std::slice::from_ref(&note.id)).unwrap();
        s.restore(&before).unwrap();
        assert_eq!(s.node(&note.id).unwrap().unwrap().board, BoardId::inbox());
        assert!(s.graph().unwrap().edges.is_empty());

        s.restore(&after).unwrap();
        assert_eq!(s.node(&note.id).unwrap().unwrap().board, home);
        assert_eq!(s.graph().unwrap().edges.len(), 1);
    }

    #[test]
    fn restoring_a_snapshot_undoes_a_delete_with_its_edges_and_redoes_it() {
        let (d, s) = store();
        let a = s.create_note("A", "one", None).unwrap();
        let b = s.create_image(&crate::test_support::png(2, 1), "png", None).unwrap();
        s.connect(&a.id, &b.id, Some("shows")).unwrap();
        let ids = [a.id.clone(), b.id.clone()];

        let before = s.snapshot(&ids).unwrap();
        s.delete_node(&a.id).unwrap();
        s.delete_node(&b.id).unwrap();
        let after = s.snapshot(&ids).unwrap();

        s.restore(&before).unwrap();
        let g = s.graph().unwrap();
        assert_eq!(g.nodes, vec![a.clone(), b.clone()]);
        assert_eq!(g.edges[0].label.as_deref(), Some("shows"));
        assert!(d.path().join("shots").join(format!("{}.png", b.id)).exists());
        assert_eq!(s.search("one", 5).unwrap()[0].node.id, a.id, "the search index followed");

        s.restore(&after).unwrap();
        assert!(s.graph().unwrap().nodes.is_empty());
    }

    #[test]
    fn restoring_before_a_create_removes_what_was_created() {
        let (_d, s) = store();
        let a = s.create_note("A", "", None).unwrap();
        let before = s.snapshot(std::slice::from_ref(&a.id)).unwrap();
        let b = s.create_note("B", "", None).unwrap();
        s.connect(&a.id, &b.id, None).unwrap();
        s.update_text(&a.id, Some("A2"), None).unwrap();
        let before = before.with_absent([b.id.clone()]);

        s.restore(&before).unwrap();
        let g = s.graph().unwrap();
        assert_eq!(g.nodes.iter().map(|n| n.title.as_str()).collect::<Vec<_>>(), ["A"]);
        assert!(g.edges.is_empty());
    }

    #[test]
    fn bracketed_titles_become_edges_that_follow_the_body_and_the_titles() {
        let (_d, s) = store();
        let rust = s.create_note("Rust", "", None).unwrap();
        let note = s.create_note("Plan", "Learn [[rust]] and [[GPUI]]", None).unwrap();
        let mention = |s: &Store| s.graph().unwrap().edges.iter().filter(|e| e.mention).map(|e| e.to.clone()).collect::<Vec<_>>();
        assert_eq!(mention(&s), std::slice::from_ref(&rust.id));

        let gpui = s.create_note("Draft", "", None).unwrap();
        s.update_text(&gpui.id, Some("GPUI"), None).unwrap();
        assert_eq!(mention(&s), [rust.id.clone(), gpui.id.clone()]);

        s.update_text(&note.id, None, Some("Only [[GPUI]] now")).unwrap();
        assert_eq!(mention(&s), std::slice::from_ref(&gpui.id));

        s.connect(&note.id, &gpui.id, Some("uses")).unwrap();
        s.update_text(&note.id, None, Some("nothing")).unwrap();
        let edges = s.graph().unwrap().edges;
        assert_eq!((edges.len(), edges[0].mention, edges[0].label.as_deref()), (1, false, Some("uses")));
    }

    #[test]
    fn search_folds_accents_matches_word_starts_ranks_titles_and_marks_matches() {
        let (_d, s) = store();
        let body = s.create_note("Breakfast", "a strong café before work", None).unwrap();
        let title = s.create_note("Cafe notes", "", None).unwrap();
        let inside = s.create_note("secondbrain", "", None).unwrap();

        let hits = s.search("cafe", 10).unwrap();
        assert_eq!(hits.iter().map(|h| &h.node.id).collect::<Vec<_>>(), [&title.id, &body.id]);
        assert_eq!(hits[0].snippet, "", "a title match needs no snippet");
        assert!(hits[1].snippet.contains("\u{2}café\u{3}"), "{:?}", hits[1].snippet);

        assert_eq!(s.search("str caf", 10).unwrap()[0].node.id, body.id, "every word, each a prefix");
        assert_eq!(s.search("brain", 10).unwrap()[0].node.id, inside.id, "inside a word, as a fallback");
        assert!(s.search("\" * (", 10).unwrap().is_empty());
    }

    #[test]
    fn a_v8_database_gains_shapes_and_colors_and_keeps_its_nodes_and_search() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(dir.path()).unwrap();
        let note = s.create_note("Kept", "ownership", None).unwrap();
        // Back to the v8 table: no form or color, and a kind CHECK without shapes.
        let old = NODE_COLUMNS[..21].join(", ");
        s.conn
            .execute_batch(&format!(
                "{} INSERT INTO nodes_old ({old}) SELECT {old} FROM nodes;
                 DROP TABLE nodes_fts; DROP TABLE nodes; ALTER TABLE nodes_old RENAME TO nodes;
                 CREATE INDEX nodes_by_board ON nodes (board);",
                nodes_v6_ddl("nodes_old")
            ))
            .and_then(|()| s.conn.execute_batch(FTS_DDL))
            .and_then(|()| s.conn.execute_batch("INSERT INTO nodes_fts (id, title, body, source, content) SELECT id, title, body, '', '' FROM nodes; PRAGMA user_version = 8;"))
            .unwrap();
        assert!(s.conn.execute("INSERT INTO nodes (id, kind, board, x, y, w, h, created_at, updated_at) VALUES ('s', 'shape', 'b', 0, 0, 1, 1, 1, 1)", []).is_err());
        drop(s);

        let s = Store::open(dir.path()).unwrap();
        assert_eq!(s.conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 9);
        assert_eq!(s.graph().unwrap().nodes, vec![note.clone()]);
        assert_eq!(s.node(&note.id).unwrap().unwrap().color, None);
        assert_eq!(s.search("ownership", 5).unwrap()[0].node.id, note.id, "the old text is still searchable");
        let shape = s.create_shape(Form::Ellipse, "searchable shape", None).unwrap();
        assert_eq!(s.search("searchable", 5).unwrap()[0].node.id, shape.id, "new rows reach the index through the rebuilt triggers");
    }

    #[test]
    fn a_shape_keeps_its_form_title_and_place() {
        let (_d, s) = store();
        let shape = s.create_shape(Form::Diamond, "Decide", Some((30.0, 40.0))).unwrap();
        assert_eq!(shape.kind, NodeKind::Shape { form: Form::Diamond });
        assert_eq!((shape.title.as_str(), shape.body.as_str(), shape.color), ("Decide", "", None));
        assert_eq!(shape.rect, Rect { x: 30.0, y: 40.0, w: 160.0, h: 96.0 });
        assert_eq!(s.node(&shape.id).unwrap().unwrap(), shape);

        let before = shape.updated_at;
        s.set_form(&shape.id, Form::Rounded).unwrap();
        let after = s.node(&shape.id).unwrap().unwrap();
        assert_eq!(after.kind, NodeKind::Shape { form: Form::Rounded });
        assert!(after.updated_at >= before);
    }

    #[test]
    fn a_color_round_trips_and_none_clears_it() {
        let (_d, s) = store();
        let note = s.create_note("N", "", None).unwrap();
        let shape = s.create_shape(Form::Rect, "S", None).unwrap();
        s.set_color(&note.id, Some(Hue::Orange)).unwrap();
        s.set_color(&shape.id, Some(Hue::Green)).unwrap();
        assert_eq!(s.node(&note.id).unwrap().unwrap().color, Some(Hue::Orange));
        assert_eq!(s.node(&shape.id).unwrap().unwrap().color, Some(Hue::Green));
        s.set_color(&note.id, None).unwrap();
        assert_eq!(s.node(&note.id).unwrap().unwrap().color, None);

        let group = s.create_group("G", Rect { x: 0.0, y: 0.0, w: 10.0, h: 10.0 }).unwrap();
        assert!(s.set_color(&group.id, Some(Hue::Pink)).is_err(), "a frame takes no color");
    }

    #[test]
    fn only_a_shape_has_a_form_to_change() {
        let (_d, s) = store();
        let note = s.create_note("N", "", None).unwrap();
        assert_eq!(s.set_form(&note.id, Form::Ellipse).unwrap_err().to_string(), "only a shape has a form");
        assert_eq!(s.node(&note.id).unwrap().unwrap().kind, NodeKind::Note);
    }

    #[test]
    fn an_empty_shape_goes_to_the_trash_where_an_empty_note_does_not() {
        let (_d, s) = store();
        let shape = s.create_shape(Form::Rect, "", None).unwrap();
        s.delete_node(&shape.id).unwrap();
        assert_eq!(trashed_ids(&s), vec![shape.id.clone()]);
        let back = s.untrash(&shape.id, s.board()).unwrap();
        assert_eq!(back.kind, NodeKind::Shape { form: Form::Rect });
    }

    #[test]
    fn a_trash_snapshot_saved_before_colors_still_comes_back() {
        let (_d, s) = store();
        let note = s.create_note("Old", "from before", None).unwrap();
        let mut snapshot = s.snapshot(std::slice::from_ref(&note.id)).unwrap();
        snapshot.rows[0].truncate(21);
        s.conn.execute("DELETE FROM nodes WHERE id = ?1", [&note.id.0]).unwrap();
        s.conn
            .execute("INSERT INTO trash (id, deleted_at, snapshot) VALUES (?1, ?2, ?3)", params![note.id.0, now(), snapshot.to_json().unwrap()])
            .unwrap();
        let json: serde_json::Value = serde_json::from_str(&snapshot.to_json().unwrap()).unwrap();
        assert_eq!(json["rows"][0].as_array().unwrap().len(), 21, "the saved row has no form or color");

        assert_eq!(trashed_ids(&s), vec![note.id.clone()]);
        let back = s.untrash(&note.id, s.board()).unwrap();
        assert_eq!((back.title.as_str(), back.color), ("Old", None));
    }
}
