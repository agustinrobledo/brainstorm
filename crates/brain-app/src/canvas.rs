use crate::block_editor::ImageSource;
use crate::blocks::BlockId;
use crate::camera::{Camera, World};
use crate::card_text::{self, CardKind, CardLayout, LayoutKey, Prominence};
use crate::edges::{self, Curve};
use crate::editor::{Editor, Field};
use crate::interaction::{
    Hit, Interaction, drag_set, hit_test, marquee_hits, rect_between, resized,
};
use crate::kind;
use crate::node_view::{self, Chrome};
use crate::palette::{self, Palette};
use crate::bottom_bar;
use crate::top_bar;
use crate::zen::{self, Exit, Zen};
use crate::style::{self, Typography as _, len, radius, space, text};
use crate::zoomed::zoomed;
use anyhow::Result;
use brain_core::{
    Edge, Graph, IMAGE_SIZE, LINK_SIZE, NOTE_SIZE, Node, NodeId, NodeKind, Rect, Store,
    group_rect_around, run_capture_worker,
};
use gpui::{
    App, Bounds, ClipboardEntry, Context, CursorStyle, DragMoveEvent, ExternalPaths, FocusHandle, Hsla, InteractiveElement as _, IntoElement,
    KeyBinding, KeyDownEvent, KeyUpEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement as _, PinchEvent, Pixels, PlatformInput, Point, Render, ScrollEvent, Styled as _,
    Task, Window, actions, canvas, div, fill, point, prelude::FluentBuilder as _, px, size,
};
use gpui_component::input::{Escape, MoveDown, MoveUp};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::cmp::Ordering;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::time::Duration;

actions!(
    canvas,
    [
        DeleteSelected,
        EditSelected,
        ConnectSelected,
        GroupSelected,
        PasteClipboard,
        FitAll,
        TogglePalette,
        SelectAll
    ]
);

const CONTEXT: &str = "Canvas";
const POLL_INTERVAL: Duration = Duration::from_millis(400);
const SAVE_DEBOUNCE: Duration = Duration::from_millis(300);
const DRAG_THRESHOLD: f32 = 3.0;
const GRID_STEP: f32 = 24.0;
/// Clear space between nodes created side by side from one drop.
const FILE_ROW_GAP: f32 = 40.0;

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("backspace", DeleteSelected, Some(CONTEXT)),
        KeyBinding::new("delete", DeleteSelected, Some(CONTEXT)),
        KeyBinding::new("enter", EditSelected, Some(CONTEXT)),
        KeyBinding::new("escape", Escape, Some(CONTEXT)),
        KeyBinding::new("cmd-l", ConnectSelected, Some(CONTEXT)),
        KeyBinding::new("cmd-g", GroupSelected, Some(CONTEXT)),
        KeyBinding::new("cmd-v", PasteClipboard, Some(CONTEXT)),
        KeyBinding::new("cmd-0", FitAll, Some(CONTEXT)),
        KeyBinding::new("cmd-k", TogglePalette, Some(CONTEXT)),
        KeyBinding::new("cmd-a", SelectAll, Some(CONTEXT)),
    ]);
}

pub struct Canvas {
    store: Store,
    /// `Store::data_version` at the last reload; a different value means another
    /// process committed.
    seen_version: i64,
    graph: Graph,
    /// Nodes the user has clicked, oldest raise first. `restack` puts them above
    /// the rest of `graph.nodes`, so the order survives every reload.
    raised: Vec<NodeId>,
    /// Laid-out card text per node; recomputed only when its key changes.
    layouts: HashMap<NodeId, (LayoutKey, Rc<CardLayout>)>,
    camera: Camera,
    selection: BTreeSet<NodeId>,
    interaction: Interaction,
    hovered: Option<NodeId>,
    space_held: bool,
    editing: Option<Editor>,
    /// Not `Closed` only while `editing` is a note's editor.
    zen: Zen,
    palette: Option<Palette>,
    shortcuts_open: bool,
    capture_running: Arc<AtomicBool>,
    focus: FocusHandle,
}

impl Canvas {
    pub fn new(store: Store, window: &mut Window, cx: &mut Context<Self>) -> Result<Self> {
        let graph = store.graph()?;
        let mut camera = Camera::default();
        camera.fit(graph.nodes.iter().map(|n| n.rect), window.viewport_size());
        let focus = cx.focus_handle();
        focus.focus(window, cx);

        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(POLL_INTERVAL).await;
                if this.update_in(cx, |this, window, cx| this.poll(window, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();

        let mut this = Self {
            seen_version: store.data_version()?,
            store,
            graph,
            raised: Vec::new(),
            layouts: HashMap::new(),
            camera,
            selection: BTreeSet::new(),
            interaction: Interaction::Idle,
            hovered: None,
            space_held: false,
            editing: None,
            zen: Zen::Closed,
            palette: None,
            shortcuts_open: false,
            capture_running: Arc::new(AtomicBool::new(false)),
            focus,
        };
        this.restack();
        this.ensure_capture();
        Ok(this)
    }

    fn node(&self, id: &NodeId) -> Option<&Node> {
        self.graph.nodes.iter().find(|n| &n.id == id)
    }

    /// Lays out every card and sets each node's height to what its text needs.
    /// Heights live in memory only, so hit testing, edge routing and fit-all
    /// agree with what is drawn.
    fn fit_cards(&mut self, window: &Window, cx: &App) {
        let mut degree: HashMap<NodeId, usize> = HashMap::new();
        for e in &self.graph.edges {
            *degree.entry(e.from.clone()).or_default() += 1;
            *degree.entry(e.to.clone()).or_default() += 1;
        }
        let editing = self.card_editor().map(|e| e.id.clone());
        let held: Vec<NodeId> = self.interaction.held_nodes().into_iter().cloned().collect();
        let mut refitted = Vec::new();
        for node in &mut self.graph.nodes {
            let editing_this = editing.as_ref() == Some(&node.id);
            let key = LayoutKey {
                title: node.title.clone(),
                body: node.body.clone(),
                width: node.rect.w,
                kind: CardKind::of(&node.kind),
                prominence: Prominence::from_edge_count(
                    degree.get(&node.id).copied().unwrap_or(0),
                ),
                editing: editing_this,
            };
            let fresh = self.layouts.get(&node.id).is_some_and(|(k, _)| *k == key);
            if !fresh {
                let layout = Rc::new(card_text::layout(&key, window, cx));
                self.layouts.insert(node.id.clone(), (key, layout));
            }
            let Some(height) = self.layouts[&node.id].1.height else { continue };
            let previous = node.rect.h;
            node.rect.h = height;
            if height > previous + 0.5 {
                refitted.push((node.id.clone(), Rect { h: previous, ..node.rect }));
            }
            // The store keeps the fitted height so other processes (the MCP
            // placing nodes) see the card as drawn. `previous` is the stored
            // height right after a reload, so unchanged nodes never write.
            if !editing_this
                && !held.contains(&node.id)
                && (node.rect.h - previous).abs() > 0.5
                && let Err(e) = self.store.set_height(&node.id, node.rect.h)
            {
                eprintln!("brain: saving card height: {e:#}");
            }
        }
        for (id, old) in refitted {
            for group in brain_core::grow_frames(&mut self.graph.nodes, &id, old) {
                let Some(h) = self.node(&group).map(|g| g.rect.h) else { continue };
                if let Err(e) = self.store.set_height(&group, h) {
                    eprintln!("brain: saving group height: {e:#}");
                }
            }
        }
        let alive: BTreeSet<&NodeId> = self.graph.nodes.iter().map(|n| &n.id).collect();
        self.layouts.retain(|id, _| alive.contains(id));
    }

    /// Puts `ids` on top, the last one topmost. Paint order and hit testing both
    /// follow `graph.nodes`, so this is all a raise needs to change.
    fn raise(&mut self, ids: &[NodeId]) {
        self.raised.retain(|id| !ids.contains(id));
        self.raised.extend_from_slice(ids);
        self.restack();
    }

    /// Groups go under everything, the larger first so a nested group sits
    /// above the one around it. Then never-raised nodes in created order, then
    /// raised ones in raise order. The store always returns created order, so
    /// this runs after every load.
    fn restack(&mut self) {
        let alive: BTreeSet<&NodeId> = self.graph.nodes.iter().map(|n| &n.id).collect();
        self.raised.retain(|id| alive.contains(id));
        let raised = &self.raised;
        let lift = |n: &Node| raised.iter().position(|id| *id == n.id).map_or(0, |i| i + 1);
        let area = |n: &Node| n.rect.w * n.rect.h;
        self.graph.nodes.sort_by(|a, b| {
            match (a.kind == NodeKind::Group, b.kind == NodeKind::Group) {
                (true, true) => area(b).total_cmp(&area(a)),
                (true, false) => Ordering::Less,
                (false, true) => Ordering::Greater,
                (false, false) => lift(a).cmp(&lift(b)),
            }
        });
    }

    fn set_rect(&mut self, id: &NodeId, rect: Rect) {
        if let Some(node) = self.graph.nodes.iter_mut().find(|n| &n.id == id) {
            node.rect = rect;
        }
    }


    fn poll(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.store.data_version() {
            Ok(version) if version != self.seen_version => {
                self.seen_version = version;
                self.reload(window, cx);
            }
            Ok(_) => {}
            Err(e) => eprintln!("brain: reading data_version: {e:#}"),
        }
        // Checked on every tick, not only on change: a link queued while the
        // previous worker was exiting would otherwise wait forever.
        self.ensure_capture();
    }

    /// Replaces the snapshot with the store's, keeping whatever the user is
    /// holding: rects under the pointer and unsaved text in the editor.
    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let held: Vec<(NodeId, Rect)> = self
            .interaction
            .held_nodes()
            .into_iter()
            .filter_map(|id| Some((id.clone(), self.node(id)?.rect)))
            .collect();
        match self.store.graph() {
            Ok(graph) => self.graph = graph,
            Err(e) => {
                eprintln!("brain: loading graph: {e:#}");
                return;
            }
        }
        for (id, rect) in held {
            self.set_rect(&id, rect);
        }
        self.restack();

        let alive: BTreeSet<&NodeId> = self.graph.nodes.iter().map(|n| &n.id).collect();
        self.selection.retain(|id| alive.contains(id));
        self.hovered = self.hovered.take().filter(|id| alive.contains(id));
        if let Some(mut editor) = self.editing.take() {
            match self.graph.nodes.iter().find(|n| n.id == editor.id) {
                Some(node) => {
                    editor.adopt_foreign(node, window, cx);
                    self.editing = Some(editor);
                }
                // Deleted by another process while open: nothing left to edit.
                None => {
                    self.zen = Zen::Closed;
                    self.focus.focus(window, cx);
                }
            }
        }
        self.ensure_capture();
        cx.notify();
    }

    /// Runs a store write, then reloads so the view shows exactly what was stored.
    fn commit(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        write: impl FnOnce(&Store) -> Result<()>,
    ) {
        if let Err(e) = write(&self.store) {
            eprintln!("brain: {e:#}");
        }
        self.reload(window, cx);
    }

    /// Starts the capture worker if a picture is waiting and none is running here.
    /// Its results arrive through `poll`, like any other process's writes.
    fn ensure_capture(&self) {
        // Tests finish captures by hand through the store; a real worker would
        // launch Chrome and Quick Look.
        if cfg!(test)
            || !kind::awaits_capture(&self.graph.nodes)
            || self.capture_running.swap(true, SeqCst)
        {
            return;
        }
        let running = self.capture_running.clone();
        let dir = self.store.dir().to_path_buf();
        std::thread::spawn(move || {
            if let Err(e) = run_capture_worker(&dir) {
                eprintln!("brain: capture worker: {e:#}");
            }
            running.store(false, SeqCst);
        });
    }

    pub fn retry_capture(&mut self, id: &NodeId, window: &mut Window, cx: &mut Context<Self>) {
        self.commit(window, cx, |store| store.recapture(id));
    }


    fn start_editing(&mut self, id: &NodeId, window: &mut Window, cx: &mut Context<Self>) {
        self.stop_editing(window, cx);
        let Some(node) = self.node(id) else { return };
        let note = node.kind == NodeKind::Note;
        let has_body = CardKind::of(&node.kind).has_body();
        let field = if node.title.is_empty() || !has_body { Field::Title } else { Field::Body };
        let editor = Editor::new(node, window, cx);
        editor.focus(field, window, cx);
        // A title with no body under it is a name: typing renames it.
        if !has_body {
            editor.select_title(cx);
        }
        self.selection = BTreeSet::from([id.clone()]);
        self.editing = Some(editor);
        if note {
            // The bar that opens them is hidden while the page is up.
            self.shortcuts_open = false;
            self.zen = if cx.reduce_motion() {
                Zen::Open
            } else {
                Zen::Opening {
                    started: cx.background_executor().now(),
                    _settle: self.after(zen::OPEN, window, cx, |this, _, cx| {
                        this.zen = Zen::Open;
                        cx.notify();
                    }),
                }
            };
        }
        cx.notify();
    }

    /// Runs `then` on this view once `delay` has passed, unless the task is dropped first.
    fn after(
        &self,
        delay: Duration,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: fn(&mut Self, &mut Window, &mut Context<Self>),
    ) -> Task<()> {
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(delay).await;
            this.update_in(cx, then).ok();
        })
    }

    /// The note whose page is up: its card is not drawn, the page stands in for it.
    fn paged_node(&self) -> Option<&NodeId> {
        self.editing.as_ref().filter(|_| !self.zen.is_closed()).map(|e| &e.id)
    }

    /// The editor when it is drawn in its card. A note's is drawn in the zen page.
    fn card_editor(&self) -> Option<&Editor> {
        self.editing.as_ref().filter(|_| self.zen.is_closed())
    }

    /// Ends the edit as the user asked to: an open page saves, shrinks into
    /// its card, and only then is the edit over.
    pub fn leave_editing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        match self.zen {
            Zen::Closing { .. } => {}
            Zen::Opening { .. } | Zen::Open if !cx.reduce_motion() => {
                self.flush_editor(window, cx);
                // Keys pressed while it shrinks are the canvas's again.
                self.focus.focus(window, cx);
                let exit = if self.is_stray(cx) { Exit::Discard } else { Exit::Home };
                self.zen = Zen::Closing {
                    started: now,
                    from: self.zen.openness(now),
                    exit,
                    _settle: self.after(zen::CLOSE, window, cx, Self::stop_editing),
                };
                cx.notify();
            }
            Zen::Closed | Zen::Opening { .. } | Zen::Open => self.stop_editing(window, cx),
        }
    }

    /// A note left with no text was a stray double-click, not a note.
    fn is_stray(&self, cx: &Context<Self>) -> bool {
        self.editing.as_ref().is_some_and(|editor| {
            editor.is_blank(cx) && self.node(&editor.id).is_some_and(|n| n.kind == NodeKind::Note)
        })
    }

    /// Ends the edit at once, page or not. A stray note is deleted here, which
    /// is when its page, faded out by now, stops standing in for its card.
    fn stop_editing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.zen = Zen::Closed;
        self.flush_editor(window, cx);
        let stray = self.is_stray(cx);
        let Some(editor) = self.editing.take() else { return };
        self.focus.focus(window, cx);
        if stray {
            self.commit(window, cx, |store| store.delete_node(&editor.id));
        }
        cx.notify();
    }

    pub fn editor_changed(&mut self, field: Field, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.editing else { return };
        editor.mark_dirty(field);
        editor.pending_save = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(SAVE_DEBOUNCE).await;
            this.update_in(cx, |this, window, cx| this.flush_editor(window, cx)).ok();
        }));
    }

    fn flush_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.editing else { return };
        let (title, body) = editor.take_changes(cx);
        if title.is_none() && body.is_none() {
            return;
        }
        let id = editor.id.clone();
        self.commit(window, cx, |store| store.update_text(&id, title.as_deref(), body.as_deref()));
    }

    /// Copies pictures into the data dir as the edited node's own, then has
    /// its body show them under block `after`.
    pub fn add_body_images(
        &mut self,
        after: BlockId,
        images: &[ImageSource],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = &self.editing else { return };
        let mut paths = Vec::new();
        for image in images {
            let saved = match image {
                ImageSource::Bytes { bytes, ext } => self.store.save_attachment(&editor.id, bytes, ext),
                ImageSource::File(path) => std::fs::read(path).map_err(anyhow::Error::from).and_then(|bytes| {
                    let ext = image_extension(&path.to_string_lossy()).unwrap_or_default();
                    self.store.save_attachment(&editor.id, &bytes, &ext)
                }),
            };
            match saved {
                Ok(path) => paths.push(path.to_string_lossy().into_owned()),
                Err(e) => eprintln!("brain: adding a picture to a note: {e:#}"),
            }
        }
        let body = editor.body.clone();
        body.update(cx, |body, cx| body.insert_images(after, &paths, window, cx));
    }

    /// Flips one task item of a note's body, from a click on its checkbox.
    pub fn toggle_task(
        &mut self,
        id: &NodeId,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(body) = self.node(id).and_then(|n| card_text::toggle_task(&n.body, index)) else {
            return;
        };
        self.commit(window, cx, |store| store.update_text(id, None, Some(&body)));
    }

    /// Enter in a title that has its own input moves on to the body, or ends
    /// the edit when the node has no body. A note's title is a row of its
    /// body, where the block editor takes the key.
    pub fn title_entered(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &self.editing else { return };
        let has_body = self.node(&editor.id).is_some_and(|n| CardKind::of(&n.kind).has_body());
        if has_body {
            editor.focus(Field::Body, window, cx);
        } else {
            self.stop_editing(window, cx);
        }
    }


    fn toggle_palette(&mut self, _: &TogglePalette, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.is_some() {
            return self.close_palette(window, cx);
        }
        self.stop_editing(window, cx);
        self.palette = Some(Palette::new(window, cx));
        cx.notify();
    }

    pub fn open_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.is_none() {
            self.toggle_palette(&TogglePalette, window, cx);
        }
    }

    pub fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.palette = None;
        self.focus.focus(window, cx);
        cx.notify();
    }

    pub fn palette_query_changed(&mut self, cx: &mut Context<Self>) {
        if let Some(palette) = &mut self.palette {
            palette.highlighted = 0;
            cx.notify();
        }
    }

    fn palette_move(&mut self, down: bool, cx: &mut Context<Self>) {
        let Some(palette) = &mut self.palette else { return };
        let last = palette.matches(&self.graph, cx).len().saturating_sub(1);
        palette.highlighted = if down {
            (palette.highlighted + 1).min(last)
        } else {
            palette.highlighted.min(last).saturating_sub(1)
        };
        cx.notify();
    }

    pub fn palette_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(palette) = &self.palette else { return };
        let matches = palette.matches(&self.graph, cx);
        let Some(id) = matches.get(palette.highlighted.min(matches.len().saturating_sub(1))) else {
            return;
        };
        let id = id.id.clone();
        self.jump_to(&id, window, cx);
    }

    pub fn jump_to(&mut self, id: &NodeId, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(node) = self.node(id) {
            self.camera.center_on(node.rect, window.viewport_size());
            self.selection = BTreeSet::from([id.clone()]);
            self.raise(std::slice::from_ref(id));
        }
        self.close_palette(window, cx);
    }


    fn escape(&mut self, _: &Escape, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.is_some() {
            self.close_palette(window, cx);
        } else if self.shortcuts_open {
            self.toggle_shortcuts(cx);
        } else if self.editing.is_some() {
            self.leave_editing(window, cx);
        } else {
            self.interaction = Interaction::Idle;
            self.selection.clear();
            cx.notify();
        }
    }

    fn delete_selected(&mut self, _: &DeleteSelected, window: &mut Window, cx: &mut Context<Self>) {
        let doomed = std::mem::take(&mut self.selection);
        self.commit(window, cx, |store| doomed.iter().try_for_each(|id| store.delete_node(id)));
    }

    fn edit_selected(&mut self, _: &EditSelected, window: &mut Window, cx: &mut Context<Self>) {
        // Enter typed into the open editor also arrives here; it belongs to the editor.
        if self.editing.is_none() && self.selection.len() == 1 {
            let id = self.selection.first().expect("len is 1").clone();
            self.start_editing(&id, window, cx);
        }
    }

    /// With exactly two nodes selected: links the older to the newer, or removes
    /// the edge if they are already linked.
    fn connect_selected(&mut self, _: &ConnectSelected, window: &mut Window, cx: &mut Context<Self>) {
        let mut ids = self.selection.iter().cloned();
        let (Some(a), Some(b), None) = (ids.next(), ids.next(), ids.next()) else { return };
        let linked = self
            .graph
            .edges
            .iter()
            .any(|e| (e.from == a && e.to == b) || (e.from == b && e.to == a));
        self.commit(window, cx, |store| {
            if linked { store.disconnect(&a, &b) } else { store.connect(&a, &b, None) }
        });
    }

    /// Frames the selection in a new group and puts the cursor in its name.
    fn group_selected(&mut self, _: &GroupSelected, window: &mut Window, cx: &mut Context<Self>) {
        let rects: Vec<Rect> = self
            .graph
            .nodes
            .iter()
            .filter(|n| self.selection.contains(&n.id))
            .map(|n| n.rect)
            .collect();
        let Some(rect) = group_rect_around(&rects) else { return };
        match self.store.create_group("Group", rect) {
            Ok(group) => {
                self.adopt(vec![group.id.clone()], window, cx);
                self.start_editing(&group.id, window, cx);
            }
            Err(e) => eprintln!("brain: grouping: {e:#}"),
        }
    }

    /// Clipboard image bytes become an image, copied files become what a drop
    /// of them would, an image's url downloads it, any other url is a link,
    /// and other text is a note.
    fn paste(&mut self, _: &PasteClipboard, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = cx.read_from_clipboard() else { return };
        let viewport = Bounds::new(Point::default(), window.viewport_size());
        let mouse = window.mouse_position();
        let anchor = if viewport.contains(&mouse) { mouse } else { viewport.center() };
        let center = self.camera.to_world(anchor);
        let top_left = |(w, h): (f32, f32)| Some((center.x - w / 2.0, center.y - h / 2.0));

        let image = item.entries().iter().find_map(|entry| match entry {
            ClipboardEntry::Image(image) => Some(image),
            _ => None,
        });
        let files = item.entries().iter().find_map(|entry| match entry {
            ClipboardEntry::ExternalPaths(paths) => Some(paths),
            _ => None,
        });
        let text = item.text().map(|t| t.trim().to_owned()).filter(|t| !t.is_empty());
        let created = if let Some(image) = image {
            self.store.create_image(&image.bytes, image.format.extension(), top_left(IMAGE_SIZE))
        } else if let Some(files) = files {
            return self.add_files(files.paths(), center, window, cx);
        } else if let Some(text) = text {
            if is_url(&text) && image_extension(&text).is_some() {
                self.store.create_image_url(&text, top_left(IMAGE_SIZE))
            } else if is_url(&text) {
                self.store.create_link(&text, None, "", top_left(LINK_SIZE))
            } else {
                self.store.create_note("", &text, top_left(NOTE_SIZE))
            }
        } else {
            return;
        };
        match created {
            Ok(node) => self.adopt(vec![node.id], window, cx),
            Err(e) => eprintln!("brain: paste: {e:#}"),
        }
    }

    /// Adds files from disk in a row whose top-left is `at`: pictures as
    /// images, copied in, everything else as a reference to the file.
    fn add_files(
        &mut self,
        paths: &[PathBuf],
        at: World,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut x = at.x;
        let mut created = Vec::new();
        for path in paths {
            match create_from_file(&self.store, path, (x, at.y)) {
                Ok(node) => {
                    x += node.rect.w + FILE_ROW_GAP;
                    created.push(node.id);
                }
                Err(e) => eprintln!("brain: adding {}: {e:#}", path.display()),
            }
        }
        self.adopt(created, window, cx);
    }

    /// Shows nodes this view just created: loaded, selected and on top.
    fn adopt(&mut self, created: Vec<NodeId>, window: &mut Window, cx: &mut Context<Self>) {
        self.reload(window, cx);
        self.raise(&created);
        self.selection = created.into_iter().collect();
    }

    fn fit_all(&mut self, _: &FitAll, window: &mut Window, cx: &mut Context<Self>) {
        self.camera.fit(self.graph.nodes.iter().map(|n| n.rect), window.viewport_size());
        cx.notify();
    }

    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.selection = self.graph.nodes.iter().map(|n| n.id.clone()).collect();
        cx.notify();
    }


    fn hit(&self, p: World) -> Hit {
        hit_test(&self.graph.nodes, p, self.camera.zoom, |id| self.shows_handles(id))
    }

    fn shows_handles(&self, id: &NodeId) -> bool {
        let editing = self.card_editor().is_some_and(|e| &e.id == id);
        !editing && (self.selection.contains(id) || self.hovered.as_ref() == Some(id))
    }

    /// The node body under `p`, ignoring handles: what a connection would land on.
    fn node_at(&self, p: World) -> Option<NodeId> {
        match hit_test(&self.graph.nodes, p, self.camera.zoom, |_| false) {
            Hit::Node(id) => Some(id),
            _ => None,
        }
    }

    /// Zooms by `factor` around the middle of the window.
    pub fn zoom_by(&mut self, factor: f32, window: &mut Window, cx: &mut Context<Self>) {
        let viewport = window.viewport_size();
        self.camera.zoom_around(point(viewport.width / 2., viewport.height / 2.), factor);
        cx.notify();
    }

    pub fn reset_zoom(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let factor = 1.0 / self.camera.zoom;
        self.zoom_by(factor, window, cx);
    }

    pub fn fit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.fit_all(&FitAll, window, cx);
    }

    pub fn toggle_shortcuts(&mut self, cx: &mut Context<Self>) {
        self.shortcuts_open = !self.shortcuts_open;
        cx.notify();
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.shortcuts_open = false;
        self.stop_editing(window, cx);
        self.focus.focus(window, cx);
        // GPUI focuses a focus-tracking element after its mouse-down listeners
        // run, which would steal focus back from an editor opened by this press.
        window.prevent_default();
        cx.notify();

        if event.button == MouseButton::Middle || self.space_held {
            self.interaction = Interaction::Panning { last: event.position };
            return;
        }
        let p = self.camera.to_world(event.position);
        match self.hit(p) {
            Hit::ConnectHandle(from) => {
                self.interaction = Interaction::Connecting { from, cursor: p };
            }
            Hit::ResizeHandle(id) => {
                if let Some(origin) = self.node(&id).map(|n| n.rect) {
                    self.interaction = Interaction::Resizing { id, start: p, origin };
                }
            }
            Hit::Node(id) => self.press_node(id, p, event, window, cx),
            Hit::Empty if event.click_count == 2 => {
                let at = (p.x - 20.0, p.y - 20.0);
                match self.store.create_note("", "", Some(at)) {
                    Ok(node) => {
                        self.reload(window, cx);
                        self.raise(std::slice::from_ref(&node.id));
                        self.start_editing(&node.id, window, cx);
                    }
                    Err(e) => eprintln!("brain: creating note: {e:#}"),
                }
            }
            Hit::Empty => {
                let base =
                    if event.modifiers.shift { self.selection.clone() } else { BTreeSet::new() };
                self.selection = base.clone();
                self.interaction = Interaction::Marquee { start: p, current: p, base };
            }
        }
    }

    fn press_node(
        &mut self,
        id: NodeId,
        p: World,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.modifiers.platform {
            if let Some(target) = self.node(&id).and_then(|n| kind::open_target(&n.kind)) {
                kind::open(&target, cx);
            }
            return;
        }
        self.raise(std::slice::from_ref(&id));
        if event.click_count == 2 {
            return self.start_editing(&id, window, cx);
        }
        if event.modifiers.shift {
            if !self.selection.remove(&id) {
                self.selection.insert(id);
            }
            return;
        }
        if !self.selection.contains(&id) {
            self.selection = BTreeSet::from([id.clone()]);
        }
        // Dragging several nodes lifts all of them, with the pressed one on top.
        let mut lifted: Vec<NodeId> =
            self.selection.iter().filter(|n| **n != id).cloned().collect();
        if !lifted.is_empty() {
            lifted.push(id.clone());
            self.raise(&lifted);
        }
        let moving = drag_set(&self.graph.nodes, &self.selection);
        let origins = self
            .graph
            .nodes
            .iter()
            .filter(|n| moving.contains(&n.id))
            .map(|n| (n.id.clone(), n.rect))
            .collect();
        self.interaction =
            Interaction::DraggingNodes { start: p, origins, pressed: id, moved: false };
    }

    fn mouse_move(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        let p = self.camera.to_world(event.position);
        let zoom = self.camera.zoom;
        // The button was released outside the window: finish the gesture now.
        if event.pressed_button.is_none() && !matches!(self.interaction, Interaction::Idle) {
            return self.finish_interaction(p, window, cx);
        }
        match &mut self.interaction {
            Interaction::Idle => {
                let hovered = match self.hit(p) {
                    Hit::Empty => None,
                    Hit::Node(id) | Hit::ResizeHandle(id) | Hit::ConnectHandle(id) => Some(id),
                };
                if hovered == self.hovered {
                    return;
                }
                self.hovered = hovered;
            }
            Interaction::Panning { last } => {
                self.camera.pan(event.position - *last);
                *last = event.position;
            }
            Interaction::DraggingNodes { start, origins, moved, .. } => {
                let (dx, dy) = (p.x - start.x, p.y - start.y);
                if !*moved && dx.hypot(dy) * zoom < DRAG_THRESHOLD {
                    return;
                }
                *moved = true;
                for (id, origin) in origins.iter() {
                    if let Some(node) = self.graph.nodes.iter_mut().find(|n| &n.id == id) {
                        node.rect = Rect { x: origin.x + dx, y: origin.y + dy, ..*origin };
                    }
                }
            }
            Interaction::Marquee { start, current, base } => {
                *current = p;
                let area = rect_between(*start, p);
                self.selection = base.clone();
                self.selection.extend(
                    self.graph.nodes.iter().filter(|n| marquee_hits(n, area)).map(|n| n.id.clone()),
                );
            }
            Interaction::Connecting { from, cursor } => {
                *cursor = p;
                let from = from.clone();
                self.hovered = self.node_at(p).filter(|id| *id != from);
            }
            Interaction::Resizing { id, start, origin } => {
                if let Some(node) = self.graph.nodes.iter_mut().find(|n| &n.id == id) {
                    node.rect = resized(&node.kind, *origin, p.x - start.x, p.y - start.y);
                }
            }
        }
        cx.notify();
    }

    fn mouse_up(&mut self, event: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        let p = self.camera.to_world(event.position);
        self.finish_interaction(p, window, cx);
    }

    /// Ends the live gesture and writes its result through to the store.
    fn finish_interaction(&mut self, p: World, window: &mut Window, cx: &mut Context<Self>) {
        match std::mem::replace(&mut self.interaction, Interaction::Idle) {
            Interaction::Idle | Interaction::Panning { .. } | Interaction::Marquee { .. } => {}
            Interaction::DraggingNodes { origins, moved: true, .. } => {
                let moved: Vec<(NodeId, Rect)> = origins
                    .into_iter()
                    .filter_map(|(id, _)| {
                        let rect = self.node(&id)?.rect;
                        Some((id, rect))
                    })
                    .collect();
                self.commit(window, cx, |store| {
                    moved.iter().try_for_each(|(id, rect)| store.set_rect(id, *rect))
                });
            }
            Interaction::DraggingNodes { pressed, moved: false, .. } => {
                self.selection = BTreeSet::from([pressed]);
            }
            Interaction::Resizing { id, .. } => {
                if let Some(rect) = self.node(&id).map(|n| n.rect) {
                    self.commit(window, cx, |store| store.set_rect(&id, rect));
                }
            }
            Interaction::Connecting { from, .. } => {
                if let Some(to) = self.node_at(p).filter(|to| *to != from) {
                    self.commit(window, cx, |store| store.connect(&from, &to, None));
                }
            }
        }
        cx.notify();
    }

    fn scroll(&mut self, event: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        let delta = event.delta.pixel_delta(window.line_height());
        if event.modifiers.platform {
            self.camera.zoom_around(event.position, (f32::from(delta.y) * 0.005).exp());
        } else {
            self.camera.pan(delta);
        }
        cx.notify();
    }

    fn pinch(&mut self, event: &PinchEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.camera.zoom_around(event.position, 1.0 + event.delta);
        cx.notify();
    }

    fn key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let typing = self.editing.is_some() || self.palette.is_some();
        if event.keystroke.key == "space" && !typing && !self.space_held {
            self.space_held = true;
            cx.notify();
        }
    }

    fn key_up(&mut self, event: &KeyUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.key == "space" && self.space_held {
            self.space_held = false;
            cx.notify();
        }
    }


    /// Edge curves with whether each touches the selection, plus the live
    /// connection preview.
    fn curves(&self) -> Vec<(Curve, bool, Option<String>)> {
        let rects: HashMap<&NodeId, Rect> =
            self.graph.nodes.iter().map(|n| (&n.id, n.rect)).collect();
        let mut curves: Vec<_> = self
            .graph
            .edges
            .iter()
            .filter_map(|e| {
                let curve = edges::route(*rects.get(&e.from)?, *rects.get(&e.to)?);
                let lit = self.selection.contains(&e.from) || self.selection.contains(&e.to);
                let label = e.label.clone().filter(|_| lit || !self.repeated_label(e));
                Some((curve, lit, label))
            })
            .collect();
        if let Interaction::Connecting { from, cursor } = &self.interaction
            && let Some(from) = rects.get(from)
        {
            let target = self.hovered.as_ref().and_then(|id| rects.get(id)).copied();
            let to = target.unwrap_or(Rect { x: cursor.x, y: cursor.y, w: 0.0, h: 0.0 });
            curves.push((edges::route(*from, to), true, None));
        }
        curves
    }

    /// Whether another edge at either end of `edge` carries the same label.
    /// Repeated labels are noise: five "feature de" into one hub say nothing.
    fn repeated_label(&self, edge: &Edge) -> bool {
        self.graph.edges.iter().any(|o| {
            !std::ptr::eq(o, edge)
                && o.label == edge.label
                && [&o.from, &o.to].iter().any(|end| **end == edge.from || **end == edge.to)
        })
    }

    fn cursor(&self) -> CursorStyle {
        match self.interaction {
            Interaction::Panning { .. } => CursorStyle::ClosedHand,
            Interaction::Resizing { .. } => CursorStyle::ResizeUpLeftDownRight,
            Interaction::Connecting { .. } => CursorStyle::Crosshair,
            _ if self.space_held => CursorStyle::OpenHand,
            _ => CursorStyle::Arrow,
        }
    }
}

/// Extensions of the pictures an image node can draw. HEIC is left out: GPUI
/// cannot decode it, so it lands as a file with a Quick Look thumbnail.
const IMAGE_EXTENSIONS: [&str; 8] = ["png", "jpg", "jpeg", "gif", "webp", "bmp", "tiff", "tif"];

/// The picture extension a path or url ends with, lowercased.
pub(crate) fn image_extension(name: &str) -> Option<String> {
    let name = name.split(['?', '#']).next()?;
    let extension = name.rsplit_once('.')?.1.to_ascii_lowercase();
    IMAGE_EXTENSIONS.contains(&extension.as_str()).then_some(extension)
}

fn create_from_file(store: &Store, path: &Path, at: (f32, f32)) -> Result<Node> {
    let image = image_extension(&path.to_string_lossy())
        .and_then(|ext| store.create_image(&std::fs::read(path).ok()?, &ext, Some(at)).ok());
    match image {
        Some(node) => Ok(node),
        // Not a picture, or one that cannot be read as its name claims.
        None => store.create_file(path, Some(at)),
    }
}

fn is_url(text: &str) -> bool {
    (text.starts_with("http://") || text.starts_with("https://"))
        && !text.contains(char::is_whitespace)
}

fn paint_grid(camera: &Camera, bounds: Bounds<Pixels>, color: Hsla, window: &mut Window) {
    let mut step = GRID_STEP * camera.zoom;
    // Zoomed far out, drop every other dot instead of drawing a solid haze.
    while step < 14.0 {
        step *= 2.0;
    }
    let first = |offset: Pixels| f32::from(offset).rem_euclid(step);
    let (width, height) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let mut y = first(camera.offset.y);
    while y < height {
        let mut x = first(camera.offset.x);
        while x < width {
            let dot = Bounds::new(bounds.origin + point(px(x - 1.0), px(y - 1.0)), size(px(2.), px(2.)));
            window.paint_quad(fill(dot, color).corner_radii(px(1.)));
            x += step;
        }
        y += step;
    }
}

impl Render for Canvas {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.fit_cards(window, cx);
        let camera = self.camera;
        let c = style::colors(cx);
        let viewport = Bounds::new(Point::default(), window.viewport_size());
        let curves = self.curves();

        let labels: Vec<_> = curves
            .iter()
            .filter_map(|(curve, _, label)| Some((camera.to_screen(curve.midpoint()), label.clone()?)))
            .map(|(at, label)| {
                // A zero-size flex box centers its overflowing child on `at`.
                div().absolute().left(at.x).top(at.y).size_0().flex().items_center().justify_center().child(
                    div()
                        .flex_none()
                        .whitespace_nowrap()
                        .px(len(space::XXS))
                        .rounded(len(radius::XS))
                        .bg(c.neutral_1)
                        .text_style(text::XS)
                        .text_color(c.neutral_7)
                        .child(label),
                )
            })
            .collect();

        let backdrop = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                paint_grid(&camera, bounds, c.neutral_4, window);
                for (curve, lit, _) in &curves {
                    let (color, width) = if *lit { (c.color_1, 2.0) } else { (c.neutral_5, 1.5) };
                    curve.paint(&camera, color, px(width), window);
                }
            },
        )
        .absolute()
        .size_full();

        let visible: Vec<(Node, Bounds<Pixels>)> = self
            .graph
            .nodes
            .iter()
            .map(|n| (n, camera.rect_to_screen(n.rect)))
            .filter(|(_, bounds)| bounds.intersects(&viewport))
            .map(|(n, bounds)| (n.clone(), bounds))
            .collect();
        let connecting = matches!(self.interaction, Interaction::Connecting { .. });
        let mut cards = Vec::with_capacity(visible.len());
        let mut handles = Vec::new();
        let paged = self.paged_node().cloned();
        let editing = self.editing.take();
        let in_card = editing.as_ref().filter(|_| self.zen.is_closed());
        for (node, bounds) in &visible {
            // The page stands in for its card until it has shrunk back into it.
            if paged.as_ref() == Some(&node.id) {
                continue;
            }
            let layout = &self.layouts[&node.id].1;
            let chrome = Chrome {
                selected: self.selection.contains(&node.id),
                connect_target: connecting && self.hovered.as_ref() == Some(&node.id),
            };
            let editor = in_card.filter(|e| e.id == node.id);
            cards.push(node_view::render(node, *bounds, chrome, editor, layout, cx));
            if editor.is_none() && !connecting && self.shows_handles(&node.id) {
                handles.push(node_view::handles(*bounds, &c));
            }
        }
        let now = cx.background_executor().now();
        let look = self.zen.look(now);
        // How much of the canvas the page covers: a discarded one lets go as it fades.
        let cover = look.openness * look.presence;
        let page = editing.as_ref().filter(|_| !self.zen.is_closed()).and_then(|editor| {
            let card = camera.rect_to_screen(self.node(&editor.id)?.rect);
            let selected = self.selection.contains(&editor.id);
            let look = zen::Look { ring: if selected { look.ring } else { 0.0 }, ..look };
            let body = &editor.body;
            Some(zen::render(look, card, camera.zoom, body, viewport.size, cx))
        });
        if self.zen.is_moving() {
            window.request_animation_frame();
        }
        self.editing = editing;

        let marquee = match &self.interaction {
            Interaction::Marquee { start, current, .. } => {
                let area = camera.rect_to_screen(rect_between(*start, *current));
                Some(
                    div()
                        .absolute()
                        .left(area.origin.x)
                        .top(area.origin.y)
                        .w(area.size.width)
                        .h(area.size.height)
                        .border_1()
                        .border_color(c.color_1)
                        .bg(style::transparent(c.color_1)),
                )
            }
            _ => None,
        };

        let mut root = div()
            .size_full()
            .relative()
            .overflow_hidden()
            .bg(c.neutral_1)
            .text_color(c.neutral_10)
            .cursor(self.cursor())
            .track_focus(&self.focus)
            .key_context(CONTEXT)
            .on_action(cx.listener(Self::escape))
            .on_action(cx.listener(Self::delete_selected))
            .on_action(cx.listener(Self::edit_selected))
            .on_action(cx.listener(Self::connect_selected))
            .on_action(cx.listener(Self::group_selected))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::fit_all))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::toggle_palette))
            .on_action(cx.listener(|this, _: &MoveUp, _, cx| this.palette_move(false, cx)))
            .on_action(cx.listener(|this, _: &MoveDown, _, cx| this.palette_move(true, cx)))
            .on_key_down(cx.listener(Self::key_down))
            .on_key_up(cx.listener(Self::key_up))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::mouse_down))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_up(MouseButton::Middle, cx.listener(Self::mouse_up))
            .on_scroll(cx.listener(Self::scroll))
            .drag_over::<ExternalPaths>(move |style, _, _, _| style.bg(c.neutral_3))
            // A drag from Finder sends no plain mouse moves, so GPUI keeps the
            // keyboard modality of the last key press, under which nothing is
            // hovered and no drop target fires. Replaying the move as one fixes it.
            .on_drag_move(|event: &DragMoveEvent<ExternalPaths>, window, cx| {
                if window.last_input_was_keyboard() {
                    let mouse_move = PlatformInput::MouseMove(event.event.clone());
                    window.defer(cx, move |window, cx| {
                        window.dispatch_event(mouse_move, cx);
                    });
                }
            })
            .on_drop(cx.listener(|this, files: &ExternalPaths, window, cx| {
                let at = this.camera.to_world(window.mouse_position());
                this.add_files(files.paths(), at, window, cx);
            }));
        root.interactivity().on_pinch(cx.listener(Self::pinch));

        root.child(backdrop)
            .child(zoomed(
                px(style::BASE_REM * camera.zoom),
                // Labels go above the cards: one hidden behind an unrelated node
                // reads as missing.
                div().absolute().size_full().children(cards).children(labels),
            ))
            .children(handles)
            .children(marquee)
            .when(self.graph.nodes.is_empty(), |el| {
                el.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_style(text::S)
                        .text_color(c.neutral_7)
                        .child("Double-click anywhere to write a note, or paste a link with ⌘V"),
                )
            })
            .children(page)
            // The bars give way to the page and are gone, taking no presses,
            // once it is fully open.
            .when(cover < 1.0, |el| {
                el.child(
                    div()
                        .absolute()
                        .inset_0()
                        .opacity(1.0 - cover)
                        .child(bottom_bar::render(
                            self.shortcuts_open,
                            camera.zoom,
                            viewport.size.height,
                            cx,
                        ))
                        .child(top_bar::fade(cx))
                        .child(top_bar::render(cx)),
                )
            })
            .children(self.palette.as_ref().map(|p| palette::render(p, &self.graph, cx)))
    }
}

#[cfg(test)]
#[path = "canvas_tests.rs"]
mod tests;
