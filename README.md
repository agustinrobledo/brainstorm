<img src="crates/brain-app/assets/icon/AppIcon.png" width="128" height="128" alt="">

# Brainstorm

An infinite canvas for notes, links, images and files, built with GPUI for macOS. Claude reads and writes the same canvas through a local MCP server, and can think about your notes from inside the app.

## Install

Download `Brainstorm-<version>.dmg` from the latest [release](https://github.com/agustinrobledo/brainstorm/releases/latest), open it and drag Brainstorm to Applications. The build is for Apple silicon and needs macOS 12 or later.

The app is signed ad hoc, not notarized. The first time, macOS says it can't check the app: open System Settings › Privacy & Security and press Open Anyway. Updates installed from inside the app don't ask again.

To build it yourself:

```sh
./scripts/bundle.sh          # builds target/Brainstorm.app (release), with brain-mcp inside
./scripts/dmg.sh             # builds target/Brainstorm-<version>.dmg
open target/Brainstorm.app
```

## Updates

The app checks GitHub Releases at launch and once a day. Settings › Updates shows a newer version, installs it over the app in place and restarts. The Settings button at the top right carries a dot while one is waiting.

To publish a version, bump `version` in `crates/brain-app/Cargo.toml` and push a matching tag (`v0.2.0`). The release workflow builds the dmg and attaches it to a new release.

## Features

### Notes

- Double-click empty space to create a note. Enter edits the selected node, Escape leaves, Tab jumps from title to body.
- A note opens for editing as a full-size page over the dimmed canvas, whatever the zoom. Escape or a click outside the page saves it and shrinks it back into its card.
- A body is edited as blocks and stored as markdown. Type `/` in an empty block to pick its kind, or type the markdown: `# `, `- `, `1. `, `[] `, or ` ``` ` then Enter for code. Enter starts a block, Shift+Enter breaks a line, Tab nests a list item. Drag a block by the grip that shows beside it on hover, or press Cmd+Shift+Up/Down, to reorder it with its nested items. Tables and quotes stay as raw markdown.
- `- [ ]` items draw checkboxes you click to toggle, with progress next to the title. Fenced blocks draw as code.
- `[[Title]]` links a note to the node with that title on the same board, and `[[Title|text]]` shows `text` instead. Typing `[[` offers the board's titles, and "Link to note" in the `/` menu starts one. While you edit, a link shows as its title and moves as one piece. Clicking it flies the camera along the connection and opens the linked note. The connection appears and goes away with the text; drawing or labelling the same connection by hand keeps it.

### Links, images and files

- Cmd+V with a URL creates a link node. Headless Chrome captures a screenshot of the page and the title is fetched.
- A link also saves the readable text of its page, so search finds words that only the page has and Claude can read it. YouTube links show the video's thumbnail with a play button, tweets show their text, and PDF links and files get a thumbnail and are searched by their text.
- Cmd+V with an image, or an image URL (downloaded in the background), creates an image node. So does dropping an image file on the canvas.
- Drop any other file to add a file node. It points at the file and is never copied; a Quick Look thumbnail is the preview. When the file moves or is deleted the card says so within a moment, and Locate… points it at the file's new place.
- Cmd-click opens a link in the browser and a file or image in its default app.

### Arranging the canvas

- The dock at the bottom center holds the tools: Select (V), Note (N), a shape (R, U, O or D, or the arrow beside it for the list) and Connector (C). Click or drag on the canvas to place one. Ask Claude sits at its end.
- Drag a node to move it. Shift-click adds to the selection, dragging on empty space draws a marquee.
- Drag a node's bottom-right corner to resize its width. Height follows the text, up to a cap, and a faded last line marks a clipped note.
- Drag the dot on a node's right edge onto another node to connect them, or press Cmd+L with two selected. Click a connection to pick it: Backspace removes it, Enter or a double-click labels it.
- Cmd+G groups the selection in a titled frame. Drag the header to move the frame and everything inside it. Drag a card onto a group to add it: the group lights up, and its frame grows if the card does not fit. Deleting a group keeps its contents.
- A dragged node snaps to the edges and centers of the nodes around it, with a guide showing the line; hold Ctrl to move freely. With two or more selected, Arrange lines them up or spaces them evenly, and Option+Cmd+arrows align their edges.

### Navigating

- Two-finger scroll pans, pinch or Cmd+scroll zooms. Cmd+0 fits everything.
- Zoomed far out, cards become plain blocks and only names show: each group's at a readable size, and the title of each card outside a group. Zooming back in fades the content in.
- The minimap above the zoom controls shows the whole board with the window's view framed. Click it to glide there, or drag on it to steer. The map button hides it.
- Ctrl+Option+1–9 saves where you're looking, and Option+1–9 glides back there. Option+← and Option+→ step through the saved views in order, to present a board. Views, beside the zoom controls, lists them to jump to, rename or delete.
- Cmd+K, or the search field in the title bar, searches every board: each word must match the start of a word, accents aside, and titles rank first. Enter jumps to the node, opening its board.

### Boards

- The menu at the top left switches, creates, renames and deletes boards. Cmd+1–9 opens them in order. Each node lives on one board, and connections stay inside a board.
- The same menu exports the selection (a selected group brings what it frames) or the whole board. A Markdown folder holds a page per note, link and file, the pictures under `attachments/`, and a `.canvas` file that Obsidian opens with the same layout and connections. PNG and PDF draw the cards as they sit on the board, through Chrome.

### Inbox and quick capture

- The Inbox at the top right holds what has no place yet, shared by every board; Cmd+I opens it. Press an item to put it at the center of the open board, or drag it where it should go.
- Ctrl+Option+Space opens a small capture window from any app, even with the canvas closed. Type a note or paste a link and press Enter to drop it in the Inbox, Shift+Enter for a new line, Esc to cancel. The app keeps running without a window, and its Dock icon opens the canvas again. If another app holds the key, it is skipped with a note in the log.

### Ask Claude

These run the `claude` CLI (`claude -p`), so it has to be installed and signed in.

- Cmd+J, or Ask Claude on the dock, asks anything about the selection. Press Enter with the field empty to summarize it, or, on a group, its contents. Claude's answer arrives as up to three new notes linked to what you asked about, and asking about an answer sends its linked notes along as context.
- Cmd+Shift+J, or the row under the ask field, sorts the loose notes of the selection (or the board) into topics. Each topic becomes a group of its notes laid out as a grid, all one undo step.
- Activity at the top right lists Claude's latest changes, from the app or the MCP server. Changed nodes glow for a moment; pressing a row selects them and brings them into view.

### Undo, Trash and backups

- Cmd+Z undoes what you did in this window (moves, edits, deletes, connections, pastes, placing from the Inbox), Cmd+Shift+Z redoes it. Changes Claude makes are pushed as undo steps too.
- Backspace deletes the selection. What you or Claude delete waits in the Trash at the top right for 30 days, and pressing it there brings it back where it was, with its connections. A deleted board's nodes go there too. An empty note is just deleted.
- While the app runs it copies the database to `backups/` once a day and keeps the last 14.

### Settings

- Cmd+, or the Settings button at the top right opens Settings. Appearance picks light, dark or the system's, and the canvas page tint and pattern. Claude shows the `claude` CLI's version and account, and switches that connect Claude Code and Claude Desktop to the canvas. Updates is described above.
- Every command is in the menu bar with its shortcut. Help ▸ Keyboard Shortcuts (Cmd+/) lists the rest, like gestures.

## Claude (MCP)

Settings › Claude registers the brain-mcp that ships inside the app with Claude Code (`claude mcp add -s user`) and with Claude Desktop (`claude_desktop_config.json`, which takes effect after restarting Claude Desktop). To register a build from source by hand:

```sh
cargo build --release -p brain-mcp
claude mcp add brainstorm -s user -- "$PWD/target/release/brain-mcp"
```

Claude can add notes, links, images (by URL or local path) and files, connect and group nodes, list and create boards, search every board and read a node with its neighborhood. It writes to the board you have open unless it names another, or leaves a node in the Inbox when it is not clear where it belongs. Changes appear on the open canvas within half a second.

See [`crates/brain-mcp/README.md`](crates/brain-mcp/README.md) for the tools and the Claude Desktop config.

## Data

Everything lives in `~/Library/Application Support/brainstorm`: `brain.db`, `shots/` (pictures), `backups/` and the chosen `appearance`. Set `BRAIN_HOME` to use another folder.

To restore a backup, quit the app and copy `backups/brain-<date>.db` over `brain.db`. Pictures of deleted nodes stay in `shots/` while the node is in the Trash, and are cleaned up when the app starts after it leaves.

## Layout

- `crates/brain-core` owns the SQLite store, the node and edge model, and page capture.
- `crates/brain-app` is the GPUI canvas.
- `crates/brain-mcp` is the stdio MCP server.
