# brain-mcp

A local stdio MCP server for the second brain canvas. Claude can read the brain and add to it. The desktop app shows changes live.

## Build

```
cargo build --release -p brain-mcp
```

## Register with Claude Code

```
claude mcp add secondbrain -- /abs/path/target/release/brain-mcp
```

## Register with Claude Desktop

Add this to `claude_desktop_config.json`.

```json
{
  "mcpServers": {
    "secondbrain": {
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
- `create_note` adds an atomic markdown note, optionally linked to existing nodes.
- `add_link` saves a web page and captures a screenshot in the background. Needs Chrome.
- `update_node` changes the title, replaces the body, or appends a paragraph.
- `connect` and `disconnect` manage labelled edges.
- `delete_node` removes a node and its edges.
