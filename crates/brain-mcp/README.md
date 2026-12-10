# brain-mcp

A local stdio MCP server for the Brainstorm canvas. Claude can read the brain and add to it. The desktop app shows changes live.

If you installed the app, Settings › Claude registers the brain-mcp inside it with Claude Code and Claude Desktop. The steps below are for a build from source.

## Build

```
cargo build --release -p brain-mcp
```

## Register with Claude Code

```
claude mcp add brainstorm -s user -- /abs/path/target/release/brain-mcp
```

`-s user` makes it available in every project.

## Register with Claude Desktop

Add this to `claude_desktop_config.json`.

```json
{
  "mcpServers": {
    "brainstorm": {
      "command": "/abs/path/target/release/brain-mcp"
    }
  }
}
```

Set `BRAIN_HOME` in the `env` block to use a different data directory. The default is the same one the app uses.

## Tools

Nodes live on boards, one canvas each. Before every call the server follows the board the user has open in the app, so new nodes land where they are looking. Tools that create nodes, `list_nodes` and `create_group` take an optional `board` (name, case-insensitive, or id) to use another one. A node created `near` another goes on that node's board. Pass `inbox: true` to `create_note`, `add_link`, `add_image` or `add_file` to leave the node in the user's inbox instead, for them to place later; it ignores `near` and `board`, and its board is named "Inbox". Node output includes the board's name.

- `search` finds nodes on every board by title, body, url, path, or the text of a saved page, tweet or PDF. Each word matches the start of a word, accents ignored, titles first. Matches in the snippet are in `**bold**`.
- `get_node` reads one node in full with its neighbors. A link or PDF file also returns `content`, the readable text of what it points at, cut at 20000 characters with `"content_truncated": true`. Edges made by a `[[Title]]` mention are marked `"via": "mention"`.
- `get_neighborhood` reads the nodes within `depth` hops (default 2, max 3) of one node, with their edges. A group and each node it frames are one hop apart and is marked `"via": "group"`. Capped at 60 nodes, nearest first.
- `list_nodes` returns every node and edge on one board. Start here.
- `list_boards` lists boards with their node counts and which one is open in the app.
- `create_board` makes an empty board without switching the one the user has open.
- `create_note` adds an atomic markdown note, optionally linked to existing nodes. Fenced code renders as code and `- [ ]` items as a checklist. `[[Exact Title]]` in the body links to that node on the same board.
- `add_link` saves a web page and captures a screenshot and its readable text in the background. Needs Chrome, except for YouTube videos (thumbnail and title), tweets (their text) and PDFs (thumbnail and text), which do not use it.
- `add_image` adds an image from a `url` (downloaded in the background) or a local `path` (copied).
- `add_file` references a file on disk and fetches a Quick Look thumbnail in the background. A file node whose file is no longer there carries `"missing": true`.
- `create_group` frames existing nodes, all on one board, in a titled group.
- `update_node` changes the title, replaces the body, or appends a paragraph. `[[Exact Title]]` mentions are kept in sync as edges.
- `connect` and `disconnect` manage labelled edges between nodes on the same board.
- `delete_node` removes a node and its edges. The node waits in the Trash for 30 days, where the user can bring it back.
