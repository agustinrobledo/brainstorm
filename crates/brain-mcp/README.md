# brain-mcp

A local stdio MCP server for the Brainstorm canvas. Claude can read the brain and add to it. The desktop app shows changes live.

## Build

```
cargo build --release -p brain-mcp
```

## Register with Claude Code

```
claude mcp add brainstorm -s user -- /abs/path/target/release/brain-mcp
```

`-s user` makes it available in every project. If you registered it as `secondbrain` before the rename, remove that entry first with `claude mcp remove secondbrain -s user`.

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

- `search` finds nodes by title, body, or url.
- `get_node` reads one node in full with its neighbors.
- `list_nodes` returns every node and edge. Start here.
- `create_note` adds an atomic markdown note, optionally linked to existing nodes. Fenced code renders as code and `- [ ]` items as a checklist.
- `add_link` saves a web page and captures a screenshot in the background. Needs Chrome.
- `add_image` adds an image from a `url` (downloaded in the background) or a local `path` (copied).
- `add_file` references a file on disk and fetches a Quick Look thumbnail in the background.
- `create_group` frames existing nodes in a titled group.
- `update_node` changes the title, replaces the body, or appends a paragraph.
- `connect` and `disconnect` manage labelled edges.
- `delete_node` removes a node and its edges.
