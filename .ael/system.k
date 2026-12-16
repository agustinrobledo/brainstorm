import ael
import ael.impl
import ael.ref

core = ael.Component("core") {
    title = "brain-core"
    statement = "The shared library: node and edge model, the SQLite store, page capture, export and self-update."
}

model = ael.Component("model") {
    title = "Model and layout"
    statement = "The crate root: node, edge, board and id types, wiki-link parsing, and placement geometry. It runs no queries itself."
    parent = ref.component("core")
    uses = [
        ael.Use(ref.component("store")) {purpose = "lib.rs is the crate root: it re-exports Store and reads image sizes through store::aspect_of"}
        ael.Use(ref.component("capture")) {purpose = "lib.rs is the crate root and re-exports the capture entry points"}
    ]
}

store = ael.Component("store") {
    title = "Store"
    statement = "The SQLite database every process reads and writes: nodes, edges, boards, views, activity, trash and backups."
    parent = ref.component("core")
    runtime = "in_process_rust_crate"
    uses = [ael.Use(ref.component("model")) {purpose = "rows decode into model types"}]
    preserves = [ref.invariant("foreign-commits-seen")]
}

process = ael.Component("process") {
    title = "Process helper"
    statement = "Builds child-process commands the same way on every platform."
    parent = ref.component("core")
}

capture = ael.Component("capture") {
    title = "Capture"
    statement = "Background jobs that fetch a link's page, screenshot it with headless Chrome, and thumbnail images, PDFs and files."
    parent = ref.component("core")
    uses = [
        ael.Use(ref.component("store")) {purpose = "claims capture jobs and writes their results"}
        ael.Use(ref.component("model")) {purpose = "job and node types"}
        ael.Use(ref.component("process")) {purpose = "spawns Chrome and Quick Look"}
    ]
}

export = ael.Component("export") {
    title = "Export"
    statement = "Writes a board or selection as a Markdown folder with an Obsidian .canvas, or as PNG and PDF through Chrome."
    parent = ref.component("core")
    uses = [
        ael.Use(ref.component("model")) {purpose = "reads the graph it writes out"}
        ael.Use(ref.component("capture")) {purpose = "finds the Chrome binary for PNG and PDF"}
        ael.Use(ref.component("process")) {purpose = "spawns Chrome"}
    ]
}

update = ael.Component("update") {
    title = "Self-update"
    statement = "Finds the newest GitHub release and swaps the installed app for it in place."
    parent = ref.component("core")
    uses = [ael.Use(ref.component("process")) {purpose = "runs ditto and PowerShell for the swap"}]
}

app = ael.Component("app") {
    title = "brain-app"
    statement = "The GPUI canvas window, quick capture, Ask Claude and the settings that connect Claude to the canvas."
    runtime = "gpui_desktop_app"
    uses = [
        ael.Use(ref.component("store")) {purpose = "loads and edits the open board"}
        ael.Use(ref.component("model")) {purpose = "draws nodes and edges"}
        ael.Use(ref.component("capture")) {purpose = "runs capture jobs in the background"}
        ael.Use(ref.component("export")) {purpose = "the board menu's export"}
        ael.Use(ref.component("update")) {purpose = "Settings, Updates"}
        ael.Use(ref.component("process")) {purpose = "runs the claude CLI"}
    ]
}

mcp = ael.Component("mcp") {
    title = "brain-mcp"
    statement = "The stdio MCP server Claude spawns to read and write the same canvas."
    runtime = "stdio_subprocess"
    uses = [
        ael.Use(ref.component("store")) {purpose = "every tool is a store read or write"}
        ael.Use(ref.component("model")) {purpose = "tool arguments and results are model types"}
        ael.Use(ref.component("capture")) {purpose = "runs a capture job for a link it adds"}
    ]
}

one_database = ael.Decision("one-database") {
    title = "One SQLite file is the only channel between processes"
    statement = "The app and every brain-mcp a client spawns open the same brain.db. SQLite in WAL mode serializes the writers, and the app notices foreign commits by polling PRAGMA data_version."
    rationale = "The store's own doc comment names the SQLite file the single source of truth shared by the app and the MCP server. Claude's changes reach the open canvas within half a second with no IPC between the two binaries."
    governs = [ref.component("store"), ref.component("app"), ref.component("mcp")]
}

migrate_once = ael.Invariant("migrate-once") {
    title = "Schema migrations are forward-only and run once"
    statement = "Opening a database walks it up to SCHEMA_VERSION in one IMMEDIATE transaction. A database from a newer binary opens and keeps its version."
    rationale = "An app and a brain-mcp from different releases can open the same brain.db. Downgrading or migrating twice would corrupt the user's only copy of their notes."
    category = "consistency"
    scope = [ref.component("store")]
}

foreign_commits_seen = ael.Invariant("foreign-commits-seen") {
    title = "A store sees commits made by another process"
    statement = "Store::data_version changes after another connection commits, so the canvas reloads what Claude wrote."
    category = "consistency"
    scope = [ref.component("store"), ref.component("app"), ref.component("mcp")]
}

snapshot_round_trip = ael.Invariant("snapshot-round-trip") {
    title = "A snapshot restores exactly what it logged"
    statement = "Snapshot JSON survives every kind of column value, REAL included, and restoring the before of an activity undoes it with its edges."
    rationale = "Undo, redo, the Trash and the Activity list all restore snapshots. brain-core enables serde_json's float_roundtrip for this."
    category = "consistency"
    scope = [ref.component("store")]
}

writes_log_activity = ael.Invariant("writes-log-activity") {
    title = "Every MCP write logs exactly one activity"
    statement = "Each write tool logs one activity row with a before and after snapshot, and read tools log none."
    rationale = "The Activity list, the glow on changed nodes and undo of Claude's changes all read the activity log."
    category = "consistency"
    scope = [ref.component("mcp"), ref.component("store")]
}

swap_is_reversible = ael.Invariant("swap-is-reversible") {
    title = "A failed update leaves the old app in place"
    statement = "Replacing the bundle or the install folder puts back everything already moved when a step fails, and a run that crashed partway is finished by the next start."
    rationale = "A half-swapped bundle leaves the user with no app at all and no in-app way to repair it."
    category = "safety"
    scope = [ref.component("update")]
}

store_restore = ael.Operation(ref.component("store"), "restore") {
    title = "Restore a snapshot"
    statement = "Puts nodes and edges back to a logged snapshot. Undo, redo, the Trash and Activity go through it."
    preserves = [ref.invariant("snapshot-round-trip")]
}

store_open = ael.Operation(ref.component("store"), "open") {
    title = "Open the store"
    statement = "Opens brain.db in WAL mode with a 5 s busy timeout and migrates it."
    effects = ["io", "blocking"]
    preserves = [ref.invariant("migrate-once")]
}

mcp_call = ael.Operation(ref.component("mcp"), "call") {
    title = "Run a tool"
    statement = "Dispatches one tools/call request to its handler and logs the write it made."
    calls = [ref.component("store").operation("restore")]
    preserves = [ref.invariant("writes-log-activity")]
}

update_install = ael.Operation(ref.component("update"), "install") {
    title = "Install a release"
    statement = "Downloads a release asset and swaps it in where the running app is installed."
    effects = ["io", "blocking"]
    preserves = [ref.invariant("swap-is-reversible")]
}

_binds = [
    impl.Bind(ref.component("model")) {owns = [impl.glob("crates/brain-core/src/lib.rs")]}
    impl.Bind(ref.component("store")) {owns = [impl.glob("crates/brain-core/src/store.rs")]}
    impl.Bind(ref.component("process")) {owns = [impl.glob("crates/brain-core/src/process.rs")]}
    impl.Bind(ref.component("capture")) {owns = [impl.glob("crates/brain-core/src/capture.rs")]}
    impl.Bind(ref.component("export")) {owns = [impl.glob("crates/brain-core/src/export.rs")]}
    impl.Bind(ref.component("update")) {owns = [impl.glob("crates/brain-core/src/update.rs")]}
    impl.Bind(ref.component("app")) {owns = [impl.glob("crates/brain-app/**")]}
    impl.Bind(ref.component("mcp")) {owns = [impl.glob("crates/brain-mcp/**")]}
    impl.Bind(ref.component("store").operation("open")) {code = [impl.symbol("Store::open", file="crates/brain-core/src/store.rs"), impl.symbol("migrate")]}
    impl.Bind(ref.component("store").operation("restore")) {code = [impl.symbol("Store::restore", file="crates/brain-core/src/store.rs")]}
    impl.Bind(ref.component("mcp").operation("call")) {code = [impl.symbol("Registry::call", file="crates/brain-mcp/src/tools.rs")]}
    impl.Bind(ref.component("update").operation("install")) {code = [impl.symbol("install", file="crates/brain-core/src/update.rs")]}
    impl.Bind(ref.invariant("migrate-once")) {verified_by = [
        impl.symbol("a_database_from_a_newer_binary_opens_and_keeps_its_version")
        impl.symbol("a_fresh_database_starts_at_the_latest_version_with_one_board")
    ]}
    impl.Bind(ref.invariant("foreign-commits-seen")) {verified_by = [impl.symbol("data_version_sees_foreign_commits")]}
    impl.Bind(ref.invariant("snapshot-round-trip")) {verified_by = [
        impl.symbol("a_snapshot_survives_json_with_every_kind_of_value")
        impl.symbol("restoring_a_snapshot_undoes_a_delete_with_its_edges_and_redoes_it")
    ]}
    impl.Bind(ref.invariant("writes-log-activity")) {verified_by = [impl.symbol("each_write_logs_one_activity_and_reads_log_none")]}
    impl.Bind(ref.invariant("swap-is-reversible")) {verified_by = [
        impl.symbol("a_failed_swap_puts_the_old_bundle_back")
        impl.symbol("a_failed_entry_puts_back_the_ones_already_moved")
        impl.symbol("a_run_that_crashed_partway_is_finished_by_the_next")
    ]}
]
