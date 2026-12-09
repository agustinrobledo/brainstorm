# Brainstorm

An infinite canvas for notes and web pages, built with GPUI. Claude reads and writes the same canvas through a local MCP server.

## Run

```sh
./scripts/bundle.sh          # builds target/Brainstorm.app (release)
open target/Brainstorm.app
```

Data lives in `~/Library/Application Support/brainstorm` (`brain.db`, `shots/`, `backups/` and the chosen `appearance`). While the app runs it copies `brain.db` to `backups/brain-<date>.db` once a day and keeps the last 14. To go back to one, quit the app and copy it over `brain.db`. Pictures of deleted nodes stay in `shots/` while the node is in the Trash, and are cleaned up when the app starts after it leaves. Data from before the rename (`secondbrain`) moves there on first launch. Set `BRAIN_HOME` to use another folder.

## Use

- Double-click empty space to create a note. Enter edits the selected node, Escape leaves, Tab jumps from title to body.
- A note opens for editing as a full-size page over the dimmed canvas, whatever the zoom. Escape or a click outside the page saves it and shrinks it back into its card.
- A body is edited as blocks and stored as markdown. Type `/` in an empty block to pick its kind, or type the markdown: `# `, `- `, `1. `, `[] `, or ` ``` ` then Enter for code. Enter starts a block, Shift+Enter breaks a line, Tab nests a list item. Drag a block by the grip that shows beside it on hover, or press Cmd+Shift+Up/Down, to reorder it with its nested items. Tables and quotes stay as raw markdown.
- Drag a node to move it. Shift-click adds to the selection. Drag on empty space draws a marquee.
- Drag a node's bottom-right corner to resize its width. Height follows the text, up to a cap, and a faded last line marks a clipped note.
- Drag the dot on a node's right edge onto another node to connect them. Cmd+L connects two selected nodes.
- Cmd+V with a URL creates a link node. Headless Chrome captures a screenshot of the page and the title is fetched.
- A link also saves the readable text of its page, so Cmd+K finds words that only the page has and Claude can read it. YouTube links show the video's thumbnail with a play button, tweets show their text, and PDF links and files get a thumbnail and are searched by their text.
- Cmd+V with an image creates an image node. So does Cmd+V with an image URL, which downloads in the background. Drop an image file on the canvas to add it.
- Drop any other file to add a file node. It points at the file and is never copied. A Quick Look thumbnail is the preview. When the file moves or is deleted, the card says so within a moment, and Locate… (or a Cmd-click) points it at the file's new place. Cmd-click opens a link in the browser and a file or image in its default app.
- A note body supports checklists and code. `- [ ]` items draw checkboxes you click to toggle, with progress next to the title. Fenced blocks draw as code.
- Cmd+G groups the selected nodes in a titled frame. Drag the header to move the frame and everything inside it. Deleting a group keeps its contents.
- Two-finger scroll pans, pinch or Cmd+scroll zooms. Cmd+0 fits everything.
- A dragged node snaps to the edges and centers of the nodes around it, with a pink guide showing the line; hold Ctrl to move freely. With two or more selected, Arrange next to Ask Claude lines them up or spaces them evenly, and Option+Cmd+arrows align their edges.
- Zoomed far out, cards become plain blocks and only names show: each group's at a readable size, and the title of each card outside a group. Zooming back in fades the cards' content in.
- Ctrl+Option+1 to 9 saves where you're looking on the board, and Option+1 to 9 glides back there. Option+← and Option+→ step through the saved views in order, to present a board. Views beside the zoom controls lists them to jump to, rename or delete.
- The minimap above the zoom controls shows the whole board with the window's view framed. Click it to glide there, or drag on it to steer. The map button beside the zoom controls hides it.
- Cmd+K searches every board: all words must match the start of a word, accents aside, and titles rank first. Enter jumps to the node, opening its board.
- The Inbox at the bottom left holds what has no place yet, shared by every board, and Cmd+I opens it. Press an item to put it at the center of the open board, or drag it to where it should go. Cmd+Z takes it back.
- Ctrl+Option+Space opens a small capture window from any app, even with the canvas closed. Type a note or paste a link and press Enter to drop it in the Inbox, Shift+Enter for a new line, Esc to cancel. The app stays running without a window, and its Dock icon opens the canvas again. The key is skipped, with a note in the log, when another app holds it.
- Backspace deletes the selection. What you or Claude delete waits in the Trash at the bottom left for 30 days, and pressing it there brings it back where it was, with its connections. A deleted board's nodes go there too. An empty note is just deleted. Cmd+Z undoes what you did in this window (moves, edits, deletes, connections, pastes), Cmd+Shift+Z redoes it. Changes Claude makes are not undone.
- Boards: the menu at the top left switches, creates, renames and deletes boards. It also exports: the selection when there is one (a selected group brings what it frames), else the whole board. A Markdown folder holds a page per note, link and file, the pictures under `attachments/`, and a `.canvas` file that Obsidian opens with the same layout and connections. PNG and PDF draw the cards as they sit on the board, through Chrome. Cmd+1 to Cmd+9 open the boards in order. Each node lives on one board, and connections stay inside a board.
- Click a connection to pick it: Backspace removes it, Enter or a double-click labels it.
- `[[Title]]` in a note links it to the node with that title on the same board, and `[[Title|text]]` shows `text` instead. Typing `[[` offers the board's titles as you type, and "Link to note" in the `/` menu starts one. While you edit, a link shows as its title and moves as one piece. Clicking it closes the note, flies the camera along the connection, and opens the linked note. The connection appears and goes away with the text. Drawing or labelling the same connection by hand keeps it.

## Claude

```sh
cargo build --release -p brain-mcp
claude mcp add brainstorm -s user -- "$PWD/target/release/brain-mcp"
```

If you registered it as `secondbrain` before the rename, remove that entry first with `claude mcp remove secondbrain -s user`.

Claude can add notes, links, images (by URL or local path) and files, group nodes, list and create boards, and search every board. It writes to the board you have open unless it names another, or leaves a node in the `inbox` when it is not clear where it belongs. Notes written by Claude can hold code blocks and checklists.

See `crates/brain-mcp/README.md` for the tools and the Claude Desktop config. Changes Claude makes appear on the open canvas within half a second.

## Layout

- `crates/brain-core` owns the SQLite store, the node and edge model, and page capture.
- `crates/brain-app` is the GPUI canvas.
- `crates/brain-mcp` is the stdio MCP server.
