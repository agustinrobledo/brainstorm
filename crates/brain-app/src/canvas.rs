use crate::activity;
use crate::block_editor::ImageSource;
use crate::blocks::BlockId;
use crate::camera::{Camera, Flight, World};
use crate::card_text::{self, CardKind, CardLayout, LayoutKey, Prominence};
use crate::edges::{self, Curve};
use crate::history::{History, Step};
use crate::trip::{self, Trip};
use crate::editor::{Editor, Field};
use crate::interaction::{
    Hit, Interaction, Landing, MIN_SHAPE_SIZE, MIN_NODE_SIZE, drag_set, hit_test, landing, marquee_hits, rect_between, resized,
};
use crate::tools::Tool;
use crate::selection_bar;
use crate::inbox::InboxDrag;
use crate::kind;
use crate::minimap::{self, Map};
use crate::views;
use crate::menus;
use crate::bruma;
use crate::node_view::{self, Chrome, Fresh};
use crate::palette::{self, Palette};
use crate::boards::Menu;
use crate::bottom_bar::{self, Shows};
use crate::align::{self, Align, Axis};
use crate::arrange;
use crate::think::{self, Ask, Organize, Organizer, Question, Source, Thinker, Thought, Topic};
use crate::keys::binding;
use crate::top_bar;
use crate::zen::{self, Exit, Zen};
use crate::style::{self, Typography as _, len, space, text};
use crate::zoomed::zoomed;
use anyhow::Result;
use brain_core::{
    export, Activity, Board, BoardId, Edge, Form, Graph, Hue, SHAPE_SIZE, IMAGE_SIZE, LINK_SIZE, NOTE_SIZE, Node, NodeId, NodeKind, Origin, Rect,
    Shot, Store, Trashed, VIEW_SLOTS, View, free_spot_near, group_rect_around, run_capture_worker,
};
use gpui::{
    App, AppContext as _, Bounds, ClipboardEntry, Context, CursorStyle, DragMoveEvent, ExternalPaths, FocusHandle, Hsla, InteractiveElement as _, IntoElement,
    KeyDownEvent, KeyUpEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement as _, PathPromptOptions, PinchEvent, Pixels, PlatformInput, Point, Render, ScrollEvent, Styled as _,
    Task, Window, actions, canvas, div, point, prelude::FluentBuilder as _, px,
};
use gpui_component::input::{Escape, InputEvent, InputState, MoveDown, MoveUp, Paste, Redo, SelectAll, Undo};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::cmp::Ordering;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::time::{Duration, Instant};

actions!(
    canvas,
    [
        DeleteSelected,
        EditSelected,
        ConnectSelected,
        GroupSelected,
        ThinkAboutSelection,
        OrganizeByTopic,
        FitAll,
        ZoomIn,
        ZoomOut,
        ActualSize,
        TogglePalette,
        ToggleInbox,
        ToggleActivity,
        ToggleTrash,
        ToggleViews,
        ToggleShortcuts,
        ToggleSettings,
        ToggleMinimap,
        NewNote,
        NewBoard,
        RenameBoard,
        DeleteBoard,
        NextView,
        PreviousView
    ]
);

/// Opens the board at this index of `Canvas::boards`.
#[derive(Clone, PartialEq, gpui::Action)]
#[action(namespace = canvas, no_json)]
pub struct SwitchBoard(pub usize);

/// Glides to the saved view in this slot.
#[derive(Clone, PartialEq, gpui::Action)]
#[action(namespace = canvas, no_json)]
pub struct GoToView(pub u8);

/// Saves where the window looks into this slot.
#[derive(Clone, PartialEq, gpui::Action)]
#[action(namespace = canvas, no_json)]
pub struct SaveView(pub u8);

/// Picks what a press on the canvas does.
#[derive(Clone, PartialEq, gpui::Action)]
#[action(namespace = canvas, no_json)]
pub struct PickTool(pub Tool);

#[derive(Clone, PartialEq, gpui::Action)]
#[action(namespace = canvas, no_json)]
pub struct AlignSelection(pub Align);

#[derive(Clone, PartialEq, gpui::Action)]
#[action(namespace = canvas, no_json)]
pub struct DistributeSelection(pub Axis);

#[derive(Clone, PartialEq, gpui::Action)]
#[action(namespace = canvas, no_json)]
pub struct ExportAs(pub Export);

const CONTEXT: &str = "Canvas";
const POLL_INTERVAL: Duration = Duration::from_millis(400);
const SAVE_DEBOUNCE: Duration = Duration::from_millis(300);
const DRAG_THRESHOLD: f32 = 3.0;
/// A press that moves less than this, in screen pixels, places a node at its default size.
const PLACE_THRESHOLD: f32 = 4.0;
/// How near, in screen pixels, a dragged selection's edge or center must come to another's to snap to it.
const SNAP_REACH: f32 = 6.0;
/// Clear space between nodes created side by side from one drop.
const FILE_ROW_GAP: f32 = 40.0;
/// Past this many sources the new notes sit by the selection without edges.
const MAX_EDGE_SOURCES: usize = 4;
const FAILURE_SHOWN: Duration = Duration::from_secs(6);
/// How long it stays once the pointer leaves it.
const FAILURE_LINGERS: Duration = Duration::from_secs(2);
/// Fewer loose notes than this have no topics worth finding.
pub const MIN_LOOSE: usize = 3;

/// Where a request to Claude is. Only one runs at a time.
pub enum Thinking {
    Idle,
    /// The question menu is open.
    Choosing(crate::ask_field::Field),
    /// `sources` are the cards Claude reads; `from` are the nodes the new notes link from,
    /// which is the selected groups when only groups were selected.
    Running { board: BoardId, anchor: Rect, sources: Vec<NodeId>, from: Vec<NodeId>, label: String },
    /// Claude is sorting loose notes into topics on `board`.
    Organizing { board: BoardId },
    Failed(String),
}

impl Thinking {
    /// Whether a request to Claude is out.
    pub fn is_running(&self) -> bool {
        matches!(self, Thinking::Running { .. } | Thinking::Organizing { .. })
    }

    /// Whether Claude is running over the card `id`.
    pub fn reads(&self, id: &NodeId) -> bool {
        matches!(self, Thinking::Running { sources, .. } if sources.contains(id))
    }
}

/// The bars' popovers. At most one is open, so opening one closes the rest.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Popover {
    Shortcuts,
    Activity,
    Inbox,
    Trash,
    Views,
    /// The forms a shape can take, over the dock.
    Shapes,
}

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        binding("backspace", DeleteSelected, Some(CONTEXT), cx),
        binding("delete", DeleteSelected, Some(CONTEXT), cx),
        binding("enter", EditSelected, Some(CONTEXT), cx),
        binding("escape", Escape, Some(CONTEXT), cx),
        binding("secondary-l", ConnectSelected, Some(CONTEXT), cx),
        binding("secondary-g", GroupSelected, Some(CONTEXT), cx),
        binding("secondary-j", ThinkAboutSelection, Some(CONTEXT), cx),
        binding("secondary-shift-j", OrganizeByTopic, Some(CONTEXT), cx),
        binding("secondary-v", Paste, Some(CONTEXT), cx),
        binding("secondary-n", NewNote, Some(CONTEXT), cx),
        binding("secondary-0", FitAll, Some(CONTEXT), cx),
        binding("secondary-=", ZoomIn, Some(CONTEXT), cx),
        binding("secondary--", ZoomOut, Some(CONTEXT), cx),
        binding("secondary-k", TogglePalette, Some(CONTEXT), cx),
        binding("secondary-i", ToggleInbox, Some(CONTEXT), cx),
        binding("secondary-/", ToggleShortcuts, Some(CONTEXT), cx),
        binding("secondary-,", ToggleSettings, Some(CONTEXT), cx),
        binding("secondary-a", SelectAll, Some(CONTEXT), cx),
        binding("secondary-z", Undo, Some(CONTEXT), cx),
        binding("secondary-shift-z", Redo, Some(CONTEXT), cx),
        binding("alt-secondary-left", AlignSelection(Align::Left), Some(CONTEXT), cx),
        binding("alt-secondary-right", AlignSelection(Align::Right), Some(CONTEXT), cx),
        binding("alt-secondary-up", AlignSelection(Align::Top), Some(CONTEXT), cx),
        binding("alt-secondary-down", AlignSelection(Align::Bottom), Some(CONTEXT), cx),
        binding("alt-left", PreviousView, Some(CONTEXT), cx),
        binding("alt-right", NextView, Some(CONTEXT), cx),
    ]);
    let boards = ["secondary-1", "secondary-2", "secondary-3", "secondary-4", "secondary-5", "secondary-6", "secondary-7", "secondary-8", "secondary-9"];
    let boards: Vec<_> = boards.into_iter().enumerate().map(|(ix, keys)| binding(keys, SwitchBoard(ix), Some(CONTEXT), cx)).collect();
    cx.bind_keys(boards);
    let tools: Vec<_> = crate::tools::ENTRIES.iter().map(|e| binding(&e.key.to_ascii_lowercase(), PickTool(e.tool), Some(CONTEXT), cx)).collect();
    cx.bind_keys(tools);
    let go = ["alt-1", "alt-2", "alt-3", "alt-4", "alt-5", "alt-6", "alt-7", "alt-8", "alt-9"];
    // ⌃⌥ and not ⌥⇧ saves: see views.rs.
    let save = ["ctrl-alt-1", "ctrl-alt-2", "ctrl-alt-3", "ctrl-alt-4", "ctrl-alt-5", "ctrl-alt-6", "ctrl-alt-7", "ctrl-alt-8", "ctrl-alt-9"];
    let slots = (1..=VIEW_SLOTS).zip(go).zip(save);
    let slots: Vec<_> = slots
        .flat_map(|((slot, go), save)| [binding(go, GoToView(slot), Some(CONTEXT), cx), binding(save, SaveView(slot), Some(CONTEXT), cx)])
        .collect();
    cx.bind_keys(slots);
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
    /// A camera move in flight, from `reveal`. Anything else that moves the camera ends it.
    glide: Option<Glide>,
    /// The camera following a drag held near the window's edge, while it lasts.
    edge_pan: Option<Task<()>>,
    /// The pointer's last move during a gesture, which the edge pan replays
    /// as the camera moves under a still pointer.
    gesture_pointer: Option<MouseMoveEvent>,
    pub boards: Vec<Board>,
    cameras: HashMap<BoardId, Camera>,
    pub board_menu: Menu,
    /// Off macOS, the app menu: which of its menus shows its commands, while open.
    pub app_menu: Option<usize>,
    history: History,
    /// The newest activity row already in `history`.
    seen_activity: i64,
    /// Nodes Claude just made or changed, and when: each glows, then its mark is dropped.
    fresh: HashMap<NodeId, Instant>,
    /// Fresh cards Claude made, not changed.
    born: std::collections::HashSet<NodeId>,
    /// Repaints while anything is fresh.
    fresh_timer: Option<Task<()>>,
    /// The popover that is open.
    pub(crate) popover: Option<Popover>,
    /// The activity list's rows, newest first; loaded each time it opens.
    pub(crate) activity_rows: Vec<Activity>,
    /// Activity arrived since the list was last open.
    pub(crate) activity_unseen: bool,
    /// What waits in the inbox, newest first.
    pub(crate) inbox: Vec<Node>,
    /// The open board's saved views, by slot.
    views: Vec<View>,
    /// The Arrange menu is open.
    arrange_open: bool,
    /// The view last jumped to, where ⌥← and ⌥→ step from.
    view_at: Option<u8>,
    renaming_view: Option<views::Renaming>,
    /// What waits in the trash, most recently deleted first.
    pub(crate) trash: Vec<Trashed>,
    edit_session: u64,
    selection: BTreeSet<NodeId>,
    selected_edge: Option<(NodeId, NodeId)>,
    label_editor: Option<LabelEditor>,
    /// Following a link: the camera belongs to it until it lands.
    trip: Option<Trip>,
    interaction: Interaction,
    /// What a press on empty canvas does; back to `Select` after one use.
    tool: Tool,
    /// The form the dock's shape button makes.
    last_form: Form,
    hovered: Option<NodeId>,
    space_held: bool,
    /// Set by a press on the title bar's own surface on Windows, which must
    /// reach the system unhandled to move the window: the canvas skips it.
    pub press_on_title_bar: bool,
    editing: Option<Editor>,
    /// Not `Closed` only while `editing` is a note's editor.
    zen: Zen,
    palette: Option<Palette>,
    /// Where the title bar laid out its search field: the palette opens there.
    pub search_bounds: Rc<std::cell::Cell<Bounds<Pixels>>>,
    /// Where the title bar laid out the trays, so their lists open right under them.
    pub trays_bounds: Rc<std::cell::Cell<Bounds<Pixels>>>,
    pub settings: Option<crate::settings::Settings>,
    thinking: Thinking,
    thinker: Thinker,
    /// Shows a finished export in Finder. Tests swap it: their platform has no Finder.
    reveal: fn(&Path, &App),
    organizer: Organizer,
    /// Clears `Thinking::Failed`; replaced with each failure so an old one cannot cut a new one short.
    failure_timer: Option<Task<()>>,
    capture_running: Arc<AtomicBool>,
    /// File nodes on this board whose file is no longer where they point.
    missing: BTreeSet<NodeId>,
    pub focus: FocusHandle,
    /// Menu bar actions dispatch along the focus path, so the canvas takes
    /// the focus back whenever nothing holds it.
    _refocus: gpui::Subscription,
    /// What the menu bar was last built from.
    pub menu_bar: Option<menus::Live>,
}

/// What the board menu exports to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Export {
    Markdown,
    Png,
    Pdf,
}

/// How strongly an edge is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Strength {
    Lit,
    Plain,
    Dimmed,
}

struct Wire {
    curve: Curve,
    strength: Strength,
    label: Option<String>,
}

struct LabelEditor {
    from: NodeId,
    to: NodeId,
    input: gpui::Entity<InputState>,
    _subscription: gpui::Subscription,
}

const EDGE_HIT: f32 = 6.0;

impl Canvas {
    pub fn new(store: Store, window: &mut Window, cx: &mut Context<Self>) -> Result<Self> {
        if let Err(e) = store.purge_orphan_shots() {
            eprintln!("brain: cleaning up shots: {e:#}");
        }
        let graph = store.graph()?;
        let boards = store.boards()?;
        let inbox = store.inbox()?;
        let saved_views = store.views(store.board())?;
        let trash = store.trash()?;
        let mut camera = Camera::default();
        camera.fit(graph.nodes.iter().map(|n| n.rect), window.viewport_size());
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let _refocus = cx.on_focus_lost(window, |this, window, cx| this.focus.focus(window, cx));
        // Settings and the bar's Settings button show the update's progress.
        cx.observe_global::<crate::updater::Updater>(|_, cx| cx.notify()).detach();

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
            // Starts at the newest row: what Claude did before is not this session's to undo.
            seen_activity: store.last_activity_seq()?,
            store,
            graph,
            raised: Vec::new(),
            layouts: HashMap::new(),
            camera,
            boards,
            cameras: HashMap::new(),
            board_menu: Menu::Closed,
            app_menu: None,
            history: History::default(),
            fresh: HashMap::new(),
            born: Default::default(),
            fresh_timer: None,
            popover: None,
            activity_rows: Vec::new(),
            activity_unseen: false,
            inbox,
            views: saved_views,
            arrange_open: false,
            view_at: None,
            renaming_view: None,
            trash,
            edit_session: 0,
            selection: BTreeSet::new(),
            selected_edge: None,
            label_editor: None,
            trip: None,
            glide: None,
            edge_pan: None,
            gesture_pointer: None,
            interaction: Interaction::Idle,
            tool: Tool::Select,
            last_form: Form::Rect,
            hovered: None,
            space_held: false,
            press_on_title_bar: false,
            editing: None,
            zen: Zen::Closed,
            palette: None,
            search_bounds: Rc::default(),
            trays_bounds: Rc::default(),
            settings: None,
            thinking: Thinking::Idle,
            thinker: Arc::new(think::claude),
            reveal: |path, cx| cx.reveal_path(path),
            organizer: Arc::new(think::organize),
            failure_timer: None,
            capture_running: Arc::new(AtomicBool::new(false)),
            missing: BTreeSet::new(),
            focus,
            _refocus,
            menu_bar: None,
        };
        this.check_files();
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
                excerpt: match (&node.kind, &node.content) {
                    (NodeKind::Link { shot: Shot::NoPicture, .. }, Some(text)) => text.clone(),
                    _ => String::new(),
                },
                width: node.rect.w,
                kind: CardKind::of(&node.kind),
                prominence: Prominence::from_edge_count(
                    degree.get(&node.id).copied().unwrap_or(0),
                ),
                editing: editing_this,
                cover: node.cover.as_ref().map(|p| p.to_string_lossy().into_owned()),
                origin: node.origin,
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
        // A card that grew (a picture arrived, its text got longer) never
        // covers the cards below it: they and the groups around it make room.
        for id in brain_core::make_room(&mut self.graph.nodes, &refitted, &held) {
            let Some(rect) = self.node(&id).map(|n| n.rect) else { continue };
            if let Err(e) = self.store.set_rect(&id, rect) {
                eprintln!("brain: saving a card moved to make room: {e:#}");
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
                self.absorb_activity(window, cx);
            }
            Ok(_) => {}
            Err(e) => eprintln!("brain: reading data_version: {e:#}"),
        }
        // Checked on every tick, not only on change: a link queued while the
        // previous worker was exiting would otherwise wait forever.
        self.ensure_capture();
        // Files move in Finder without the database changing.
        if self.check_files() {
            cx.notify();
        }
    }

    /// Looks again for the file of every file node on the board. Returns
    /// whether the set of missing ones changed.
    fn check_files(&mut self) -> bool {
        let missing: BTreeSet<NodeId> = self
            .graph
            .nodes
            .iter()
            .filter(|n| matches!(&n.kind, NodeKind::File { path, .. } if !path.exists()))
            .map(|n| n.id.clone())
            .collect();
        let changed = missing != self.missing;
        self.missing = missing;
        changed
    }

    /// Asks where the file of node `id` went and points the node there. Undoable.
    pub fn locate_file(&mut self, id: &NodeId, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Use this file".into()),
        });
        let id = id.clone();
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            this.update_in(cx, |this, window, cx| {
                this.record(std::slice::from_ref(&id), window, cx, |store| store.relink_file(&id, &path).map(|_| vec![]));
            })
            .ok();
        })
        .detach();
    }

    /// Takes in what Claude did since the last look: each change becomes an
    /// undo step, in the order it happened, and the nodes it left glow.
    fn absorb_activity(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rows = match self.store.activity_after(self.seen_activity) {
            Ok(rows) => rows,
            Err(e) => return eprintln!("brain: reading activity: {e:#}"),
        };
        if rows.is_empty() {
            return;
        }
        for row in rows {
            self.seen_activity = row.seq;
            self.mark_fresh(row.after.present(), window, cx);
            self.history.push(Step { before: row.before, after: row.after, board: row.board, typing: None });
        }
        if self.popover == Some(Popover::Activity) {
            self.load_activity();
        } else {
            self.activity_unseen = true;
        }
        cx.notify();
    }

    /// Marks `ids` as just made or changed by Claude: cards arrive under the
    /// mist, anything else glows.
    fn mark_fresh(&mut self, ids: Vec<NodeId>, window: &mut Window, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        // Made just now, not changed: it fades in under the mist.
        let seconds = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
        let born: Vec<NodeId> =
            ids.iter().filter(|id| self.node(id).is_some_and(|n| seconds - n.created_at <= BORN_WITHIN)).cloned().collect();
        self.born.extend(born);
        self.fresh.extend(ids.into_iter().map(|id| (id, now)));
        if self.fresh_timer.is_none() {
            self.fresh_timer = Some(cx.spawn_in(window, async move |this, cx| {
                while let Ok(Some(wait)) = this.update_in(cx, |this, _, cx| this.fresh_step(cx)) {
                    cx.background_executor().timer(wait).await;
                }
            }));
        }
    }


    /// Drops the marks whose glow is over and repaints the rest. Returns how
    /// long until the glow next changes, or `None` once nothing is fresh.
    fn fresh_step(&mut self, cx: &mut Context<Self>) -> Option<Duration> {
        let now = cx.background_executor().now();
        let still = cx.reduce_motion();
        let age = |at: &Instant| now.saturating_duration_since(*at);
        self.fresh.retain(|_, at| activity::glow(age(at), still).is_some());
        self.born.retain(|id| self.fresh.contains_key(id));
        cx.notify();
        let wait = self.fresh.values().map(|at| activity::steady(age(at), still).unwrap_or(GLIDE_FRAME)).min();
        if wait.is_none() {
            self.fresh_timer = None;
        }
        wait
    }

    /// How strongly `id` glows as fresh, 0 when it is not.
    fn freshness(&self, id: &NodeId, cx: &App) -> f32 {
        self.fresh_age(id, cx).and_then(|age| activity::glow(age, cx.reduce_motion())).unwrap_or(0.0)
    }

    /// How long ago Claude made or changed `id`, while that still shows.
    fn fresh_age(&self, id: &NodeId, cx: &App) -> Option<Duration> {
        let now = cx.background_executor().now();
        self.fresh.get(id).map(|at| now.saturating_duration_since(*at))
    }

    /// How `node` shows that Claude just made or changed it: a card under the
    /// mist, anything else in a glow.
    fn fresh_look(&self, node: &Node, cx: &App) -> Fresh {
        if bruma::covers(&node.kind) {
            let born = self.born.contains(&node.id);
            let mist = self.fresh_age(&node.id, cx).and_then(|age| bruma::mist(age, cx.reduce_motion(), born));
            // Its own lights, the same from frame to frame.
            let seed = {
                use std::hash::{Hash as _, Hasher as _};
                let mut hasher = std::hash::DefaultHasher::new();
                node.id.hash(&mut hasher);
                hasher.finish() as u32
            };
            let mist = mist.map(|m| bruma::Mist { seed, ..m });
            return mist.map_or(Fresh::No, Fresh::Mist);
        }
        Some(self.freshness(&node.id, cx)).filter(|glow| *glow > 0.0).map_or(Fresh::No, Fresh::Glow)
    }

    fn load_activity(&mut self) {
        self.activity_rows = self.store.recent_activity(activity::SHOWN).unwrap_or_else(|e| {
            eprintln!("brain: reading activity: {e:#}");
            Vec::new()
        });
    }

    /// Puts `to` in the popover slot, replacing whatever was there.
    fn set_popover(&mut self, to: Option<Popover>) {
        self.popover = to;
        // Arrange's menu shares the slot: one list is open at a time.
        self.arrange_open &= to.is_none();
        if to == Some(Popover::Activity) {
            self.activity_unseen = false;
            self.load_activity();
        }
    }

    /// Opens `which`, or closes it when it is the one open.
    pub(crate) fn toggle_popover(&mut self, which: Popover, cx: &mut Context<Self>) {
        self.set_popover((self.popover != Some(which)).then_some(which));
        cx.notify();
    }

    /// Closes whichever popover is open.
    pub fn close_popovers(&mut self) {
        self.set_popover(None);
        self.arrange_open = false;
    }

    /// Closes `which` if it is the one open. Returns whether it was.
    fn close_popover(&mut self, which: Popover) -> bool {
        let was = self.popover == Some(which);
        if was {
            self.popover = None;
        }
        was
    }

    /// Opens the list of what Claude changed, or closes it.
    pub fn toggle_activity(&mut self, cx: &mut Context<Self>) {
        self.toggle_popover(Popover::Activity, cx);
    }

    /// A row of the list was pressed: goes to its board, selects the nodes the
    /// change left that are still there, and brings them into view.
    pub fn show_activity(&mut self, seq: i64, window: &mut Window, cx: &mut Context<Self>) {
        self.close_popover(Popover::Activity);
        let Some(row) = std::mem::take(&mut self.activity_rows).into_iter().find(|row| row.seq == seq) else {
            return;
        };
        if row.board.is_inbox() {
            return self.open_inbox(cx);
        }
        if self.boards.iter().any(|b| b.id == row.board) {
            self.switch_board(&row.board, window, cx);
        }
        let ids: Vec<NodeId> = row.after.present().into_iter().filter(|id| self.node(id).is_some()).collect();
        self.selected_edge = None;
        self.raise(&ids);
        self.reveal(&ids, &[], window, cx);
        self.selection = ids.into_iter().collect();
        cx.notify();
    }

    /// Opens or closes the list of what waits for a place.
    pub fn toggle_inbox(&mut self, cx: &mut Context<Self>) {
        self.toggle_popover(Popover::Inbox, cx);
    }

    fn open_inbox(&mut self, cx: &mut Context<Self>) {
        self.set_popover(Some(Popover::Inbox));
        cx.notify();
    }

    /// Opens or closes the list of deleted nodes.
    pub fn toggle_trash(&mut self, cx: &mut Context<Self>) {
        self.toggle_popover(Popover::Trash, cx);
    }

    /// Brings `id` back from the trash as one undo step, on its own board
    /// (the open one when its board is gone), and selects it there.
    pub fn untrash(&mut self, id: &NodeId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(board) = self.trash.iter().find(|t| &t.node.id == id).map(|t| t.node.board.clone()) else { return };
        if board != *self.store.board() && self.boards.iter().any(|b| b.id == board) {
            self.switch_board(&board, window, cx);
        }
        let here = self.store.board().clone();
        self.record(std::slice::from_ref(id), window, cx, |store| store.untrash(id, &here).map(|_| vec![]));
        if self.node(id).is_some() {
            self.selection = BTreeSet::from([id.clone()]);
            self.raise(std::slice::from_ref(id));
            self.reveal(std::slice::from_ref(id), &[], window, cx);
        }
        cx.notify();
    }

    /// Shows the daily copies of the database in Finder.
    pub fn show_backups(&mut self, cx: &mut Context<Self>) {
        let dir = self.store.backups_dir();
        if let Err(e) = std::fs::create_dir_all(&dir) {
            eprintln!("brain: making {}: {e}", dir.display());
        }
        cx.reveal_path(&dir);
    }

    /// Puts an inbox item on the open board as one undo step and selects it.
    /// `at` is where its center goes; without it the item takes the middle of
    /// the view, or the nearest free spot when that is taken. The list stays
    /// open for the next one.
    pub fn place_inbox_item(&mut self, id: &NodeId, at: Option<World>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(size) = self.inbox.iter().find(|n| &n.id == id).map(|n| (n.rect.w, n.rect.h)) else { return };
        let (w, h) = size;
        let center = at.unwrap_or_else(|| self.camera.to_world(Bounds::new(Point::default(), window.viewport_size()).center()));
        let top_left = match at {
            Some(_) => (center.x - w / 2.0, center.y - h / 2.0),
            None => {
                let centered = Rect { x: center.x - w / 2.0, y: center.y - h / 2.0, w, h };
                let occupied: Vec<Rect> = self.graph.nodes.iter().map(|n| n.rect).collect();
                arrange::place(size, centered, &occupied)
            }
        };
        let board = self.store.board().clone();
        self.record(std::slice::from_ref(id), window, cx, |store| {
            store.place(id, &board, top_left)?;
            Ok(Vec::new())
        });
        self.adopt(vec![id.clone()], window, cx);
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
        match self.store.boards() {
            Ok(boards) => self.boards = boards,
            Err(e) => eprintln!("brain: loading boards: {e:#}"),
        }
        if !self.boards.iter().any(|b| &b.id == self.store.board())
            && let Err(e) = self.store.active_board().and_then(|b| self.store.use_board(&b))
        {
            eprintln!("brain: finding a board: {e:#}");
        }
        match self.store.inbox() {
            Ok(inbox) => self.inbox = inbox,
            Err(e) => eprintln!("brain: loading inbox: {e:#}"),
        }
        match self.store.views(self.store.board()) {
            Ok(views) => self.views = views,
            Err(e) => eprintln!("brain: loading views: {e:#}"),
        }
        self.view_at = self.view_at.filter(|slot| self.views.iter().any(|v| v.slot == *slot));
        match self.store.trash() {
            Ok(trash) => self.trash = trash,
            Err(e) => eprintln!("brain: loading the trash: {e:#}"),
        }
        match self.store.graph() {
            Ok(graph) => self.graph = graph,
            Err(e) => {
                eprintln!("brain: loading graph: {e:#}");
                return;
            }
        }
        self.check_files();
        for (id, rect) in held {
            self.set_rect(&id, rect);
        }
        self.restack();

        let alive: BTreeSet<&NodeId> = self.graph.nodes.iter().map(|n| &n.id).collect();
        self.selection.retain(|id| alive.contains(id));
        self.hovered = self.hovered.take().filter(|id| alive.contains(id));
        let edge_alive = |(from, to): &(NodeId, NodeId)| {
            self.graph.edges.iter().any(|e| (&e.from, &e.to) == (from, to))
        };
        self.selected_edge = self.selected_edge.take().filter(edge_alive);
        if self.label_editor.as_ref().is_some_and(|l| !edge_alive(&(l.from.clone(), l.to.clone()))) {
            self.label_editor = None;
        }
        if let Some(mut editor) = self.editing.take() {
            match self.graph.nodes.iter().find(|n| n.id == editor.id) {
                Some(node) => {
                    editor.adopt_foreign(node, window, cx);
                    let titles = self.link_targets(&editor.id);
                    let pictures = self.board_pictures(&editor.id);
                    editor.body.update(cx, |body, _| {
                        body.set_link_targets(titles);
                        body.set_board_pictures(pictures);
                    });
                    self.editing = Some(editor);
                }
                // Deleted by another process while open: nothing left to edit.
                None => {
                    self.zen = Zen::Closed;
                    self.focus.focus(window, cx);
                }
            }
        }
        if let Some(palette) = &mut self.palette {
            palette.refresh(&self.store, &self.graph, &self.boards, cx);
        }
        self.ensure_capture();
        cx.notify();
    }

    /// Runs a store write, then reloads so the view shows exactly what was stored.
    fn write_untracked(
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

    fn record(
        &mut self,
        ids: &[NodeId],
        window: &mut Window,
        cx: &mut Context<Self>,
        write: impl FnOnce(&Store) -> Result<Vec<NodeId>>,
    ) -> Vec<NodeId> {
        self.record_typing(ids, None, window, cx, write)
    }

    fn record_typing(
        &mut self,
        ids: &[NodeId],
        typing: Option<(NodeId, u64)>,
        window: &mut Window,
        cx: &mut Context<Self>,
        write: impl FnOnce(&Store) -> Result<Vec<NodeId>>,
    ) -> Vec<NodeId> {
        // What Claude did up to now happened before this write: it goes under it.
        self.absorb_activity(window, cx);
        let before = self.store.snapshot(ids);
        let created = write(&self.store).unwrap_or_else(|e| {
            eprintln!("brain: {e:#}");
            Vec::new()
        });
        match before {
            Ok(before) => {
                let before = before.with_absent(created.iter().cloned());
                match self.store.snapshot(before.ids()) {
                    Ok(after) if after != before => {
                        let board = self.store.board().clone();
                        self.history.push(Step { before, after, board, typing });
                    }
                    Ok(_) => {}
                    Err(e) => eprintln!("brain: reading what changed: {e:#}"),
                }
            }
            Err(e) => eprintln!("brain: reading what will change: {e:#}"),
        }
        self.reload(window, cx);
        created
    }

    fn undo(&mut self, _: &Undo, window: &mut Window, cx: &mut Context<Self>) {
        self.travel(true, window, cx);
    }

    fn redo(&mut self, _: &Redo, window: &mut Window, cx: &mut Context<Self>) {
        self.travel(false, window, cx);
    }

    fn travel(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.stop_editing(window, cx);
        self.label_editor = None;
        let step = if back { self.history.undo() } else { self.history.redo() };
        let Some(step) = step else { return };
        let snapshot = if back { step.before.clone() } else { step.after.clone() };
        let board = step.board.clone();
        if &board != self.store.board() && self.boards.iter().any(|b| b.id == board) {
            self.switch_board(&board, window, cx);
        }
        if let Err(e) = self.store.restore(&snapshot) {
            eprintln!("brain: {}: {e:#}", if back { "undo" } else { "redo" });
        }
        self.reload(window, cx);
        let alive: BTreeSet<NodeId> = self.graph.nodes.iter().map(|n| n.id.clone()).collect();
        self.selection = snapshot.present().into_iter().filter(|id| alive.contains(id)).collect();
        self.selected_edge = None;
        cx.notify();
    }

    pub fn switch_board(&mut self, board: &BoardId, window: &mut Window, cx: &mut Context<Self>) {
        if board == self.store.board() {
            return;
        }
        self.stop_editing(window, cx);
        self.label_editor = None;
        self.cameras.insert(self.store.board().clone(), self.camera);
        if let Err(e) = self.store.set_active_board(board) {
            return eprintln!("brain: opening board: {e:#}");
        }
        self.selection.clear();
        self.selected_edge = None;
        self.raised.clear();
        self.hovered = None;
        self.view_at = None;
        self.renaming_view = None;
        self.reload(window, cx);
        self.camera = match self.cameras.get(board) {
            Some(camera) => *camera,
            None => {
                let mut camera = Camera::default();
                camera.fit(self.graph.nodes.iter().map(|n| n.rect), window.viewport_size());
                camera
            }
        };
        cx.notify();
    }

    pub fn has_selection(&self) -> bool {
        !self.selection.is_empty()
    }

    pub fn board_id(&self) -> &BoardId {
        self.store.board()
    }

    pub fn board_size(&self, board: &BoardId) -> usize {
        self.store.board_size(board).unwrap_or(0)
    }

    pub fn new_board(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.store.create_board("Untitled board") {
            Ok(board) => {
                self.reload(window, cx);
                self.switch_board(&board.id, window, cx);
                self.start_renaming_board(window, cx);
            }
            Err(e) => eprintln!("brain: creating board: {e:#}"),
        }
    }

    pub fn start_renaming_board(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.boards.iter().find(|b| &b.id == self.store.board()).map(|b| b.name.clone()).unwrap_or_default();
        self.board_menu = Menu::renaming(name, window, cx);
        cx.notify();
    }

    pub fn finish_renaming_board(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Menu::Renaming { input, .. } = &self.board_menu else { return };
        let name = input.read(cx).value().trim().to_owned();
        self.board_menu = Menu::Closed;
        let board = self.store.board().clone();
        if !name.is_empty() {
            self.write_untracked(window, cx, |store| store.rename_board(&board, &name));
        }
        self.focus.focus(window, cx);
        cx.notify();
    }

    pub fn delete_board(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.board_menu = Menu::Closed;
        self.stop_editing(window, cx);
        let doomed = self.store.board().clone();
        if let Err(e) = self.store.delete_board(&doomed) {
            eprintln!("brain: deleting board: {e:#}");
        }
        self.cameras.remove(&doomed);
        self.selection.clear();
        self.selected_edge = None;
        self.raised.clear();
        self.reload(window, cx);
        let mut camera = Camera::default();
        camera.fit(self.graph.nodes.iter().map(|n| n.rect), window.viewport_size());
        self.camera = self.cameras.get(self.store.board()).copied().unwrap_or(camera);
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// What an export writes: the selection, with what its groups frame, or
    /// the whole board when nothing is selected. Named after the one group
    /// selected, else the board.
    fn export_scope(&self) -> (Graph, String) {
        let chosen: Vec<NodeId> = self.selection.iter().cloned().collect();
        let graph = export::scope(&self.graph, &chosen);
        let group = match chosen.as_slice() {
            [one] => self.node(one).filter(|n| n.kind == NodeKind::Group && !n.title.trim().is_empty()),
            _ => None,
        };
        let name = group.map(|g| g.title.trim().to_owned()).unwrap_or_else(|| {
            let board = self.boards.iter().find(|b| &b.id == self.store.board()).map(|b| b.name.trim().to_owned());
            board.filter(|n| !n.is_empty()).unwrap_or_else(|| "Untitled board".to_owned())
        });
        (graph, name)
    }

    /// Asks where, then writes the selection or the board as `format` and
    /// shows the result in Finder.
    pub fn export(&mut self, format: Export, window: &mut Window, cx: &mut Context<Self>) {
        self.set_board_menu(Menu::Closed, window, cx);
        let (graph, name) = self.export_scope();
        if graph.nodes.is_empty() {
            return self.fail("There's nothing on this board to export".to_owned(), window, cx);
        }
        let picked: Task<Option<PathBuf>> = match format {
            Export::Markdown => {
                let folders = cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some("Export here".into()) });
                cx.background_spawn(async move { folders.await.ok()?.ok()??.into_iter().next() })
            }
            Export::Png | Export::Pdf => {
                let ext = if format == Export::Png { "png" } else { "pdf" };
                let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
                let file = cx.prompt_for_new_path(&home.join("Desktop"), Some(&format!("{name}.{ext}")));
                cx.background_spawn(async move { file.await.ok()?.ok()? })
            }
        };
        cx.spawn_in(window, async move |this, cx| {
            let Some(target) = picked.await else { return };
            let work = cx.background_spawn(async move {
                match format {
                    Export::Markdown => export::to_markdown(&graph, &name, &target),
                    Export::Png => export::to_picture(&graph, &target, export::Picture::Png).map(|()| target),
                    Export::Pdf => export::to_picture(&graph, &target, export::Picture::Pdf).map(|()| target),
                }
            });
            let done = work.await;
            this.update_in(cx, |this, window, cx| match done {
                Ok(path) => (this.reveal)(&path, cx),
                Err(e) => {
                    eprintln!("brain: exporting: {e:#}");
                    this.fail(format!("Couldn't export: {e}"), window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    pub fn set_board_menu(&mut self, menu: Menu, window: &mut Window, cx: &mut Context<Self>) {
        let closing = matches!(menu, Menu::Closed);
        self.board_menu = menu;
        if closing {
            self.focus.focus(window, cx);
        }
        cx.notify();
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
        self.write_untracked(window, cx, |store| store.recapture(id));
    }


    fn start_editing(&mut self, id: &NodeId, window: &mut Window, cx: &mut Context<Self>) {
        self.stop_editing(window, cx);
        let Some(node) = self.node(id) else { return };
        let note = node.kind == NodeKind::Note;
        let has_body = CardKind::of(&node.kind).has_body();
        let field = if node.title.is_empty() || !has_body { Field::Title } else { Field::Body };
        let editor = Editor::new(node, window, cx);
        let titles = self.link_targets(id);
        let pictures = self.board_pictures(id);
        editor.body.update(cx, |body, _| {
            body.set_link_targets(titles);
            body.set_board_pictures(pictures);
        });
        self.edit_session += 1;
        self.selected_edge = None;
        editor.focus(field, window, cx);
        // A title with no body under it is a name: typing renames it.
        if !has_body {
            editor.select_title(cx);
        }
        self.selection = BTreeSet::from([id.clone()]);
        self.editing = Some(editor);
        if note {
            // The bar that opens them is hidden while the page is up.
            self.popover = None;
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

    /// The titles a `[[` link in `id` can name: every other titled node on its board, once each.
    fn link_targets(&self, id: &NodeId) -> Vec<String> {
        let mut titles: Vec<String> = Vec::new();
        for node in self.graph.nodes.iter().filter(|n| &n.id != id) {
            let title = node.title.trim();
            if !title.is_empty() && !titles.iter().any(|t| t.to_lowercase() == title.to_lowercase()) {
                titles.push(title.to_owned());
            }
        }
        titles
    }

    /// The pictures on the board a cover can be picked from, newest first:
    /// its images and the other notes' covers, each once.
    fn board_pictures(&self, id: &NodeId) -> Vec<std::path::PathBuf> {
        let mut nodes: Vec<&brain_core::Node> = self.graph.nodes.iter().filter(|n| &n.id != id).collect();
        nodes.sort_by_key(|n| std::cmp::Reverse(n.updated_at));
        let mut pictures: Vec<std::path::PathBuf> = Vec::new();
        for node in nodes {
            let picture = match &node.kind {
                NodeKind::Image { shot: Shot::Ready { path, .. }, .. } => Some(path.clone()),
                NodeKind::Note => node.cover.clone(),
                _ => None,
            };
            if let Some(picture) = picture.filter(|path| !pictures.contains(path)) {
                pictures.push(picture);
            }
        }
        pictures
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
            if self.history.forget_if_new(&editor.id) {
                self.write_untracked(window, cx, |store| store.delete_node(&editor.id));
            } else {
                self.record(std::slice::from_ref(&editor.id), window, cx, |store| store.delete_node(&editor.id).map(|_| vec![]));
            }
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
        let typing = Some((id.clone(), self.edit_session));
        self.record_typing(std::slice::from_ref(&id), typing, window, cx, |store| {
            store.update_text(&id, title.as_deref(), body.as_deref()).map(|_| vec![])
        });
    }

    /// Gives the edited note `picture` as its cover, or takes it away. Undoable.
    pub fn set_cover(&mut self, picture: Option<&std::path::Path>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.editing.as_ref().map(|e| e.id.clone()) else { return };
        self.record(std::slice::from_ref(&id), window, cx, |store| store.set_cover(&id, picture).map(|_| vec![]));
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
        self.record(std::slice::from_ref(id), window, cx, |store| store.update_text(id, None, Some(&body)).map(|_| vec![]));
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
        self.close_ask_field(window, cx);
        let mut palette = Palette::new(window, cx);
        palette.refresh(&self.store, &self.graph, &self.boards, cx);
        self.palette = Some(palette);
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

    /// The pointer moves the palette's one highlighted row, as the arrows do.
    pub fn highlight_palette_row(&mut self, ix: usize, cx: &mut Context<Self>) {
        if let Some(palette) = &mut self.palette
            && palette.highlighted != ix
        {
            palette.highlighted = ix;
            cx.notify();
        }
    }

    pub fn palette_query_changed(&mut self, cx: &mut Context<Self>) {
        if let Some(palette) = &mut self.palette {
            palette.highlighted = 0;
            palette.refresh(&self.store, &self.graph, &self.boards, cx);
            cx.notify();
        }
    }

    fn palette_move(&mut self, down: bool, cx: &mut Context<Self>) {
        let Some(palette) = &mut self.palette else { return };
        let last = palette.rows.len().saturating_sub(1);
        palette.highlighted = if down {
            (palette.highlighted + 1).min(last)
        } else {
            palette.highlighted.min(last).saturating_sub(1)
        };
        cx.notify();
    }

    pub fn palette_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(palette) = &self.palette else { return };
        let rows = &palette.rows;
        let Some(row) = rows.get(palette.highlighted.min(rows.len().saturating_sub(1))) else {
            return;
        };
        let id = row.node.id.clone();
        self.jump_to(&id, window, cx);
    }

    /// Leaves the note being edited for the node its `[[title]]` names on
    /// this board: shown, and opened when it is a note.
    pub fn open_link(&mut self, title: &str, ghost: Option<trip::Ghost>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.graph.nodes.iter().find(|n| n.title.trim().to_lowercase() == title) else { return };
        let to = (target.id.clone(), target.rect);
        let from = self.editing.as_ref().and_then(|e| Some((e.id.clone(), self.node(&e.id)?.rect)));
        let (Some(from), false) = (from, cx.reduce_motion()) else {
            self.stop_editing(window, cx);
            return self.arrive(to.0, window, cx);
        };
        self.leave_editing(window, cx);
        let arrive = self.after(trip::ARRIVE_AT, window, cx, |this, window, cx| {
            if let Some(to) = this.trip.as_ref().map(|t| t.to.clone()) {
                this.camera = this.trip.as_ref().expect("checked").camera(cx.background_executor().now(), window.viewport_size());
                this.arrive(to, window, cx);
            }
        });
        let end = self.after(trip::END, window, cx, |this, _, cx| {
            this.end_trip(cx);
            cx.notify();
        });
        let now = cx.background_executor().now();
        self.trip = Some(Trip::new(from, to, ghost, self.camera, window.viewport_size(), now, [arrive, end]));
        cx.notify();
    }

    /// Ends a link's trip on its node: centered, selected, and open when it is
    /// a note. A title the link's text is still flying to stays hidden.
    fn arrive(&mut self, id: NodeId, window: &mut Window, cx: &mut Context<Self>) {
        let note = self.node(&id).is_some_and(|n| n.kind == NodeKind::Note);
        self.jump_to(&id, window, cx);
        if note {
            self.start_editing(&id, window, cx);
            if self.trip.as_ref().is_some_and(|t| t.carries_text())
                && let Some(editor) = &self.editing
            {
                editor.body.update(cx, |body, cx| body.set_title_hidden(true, cx));
            }
        }
    }

    /// The ring a page carries from its card: a selected card's, except on a
    /// page reached through a link, which arrives without one.
    fn page_ring(&self, id: &NodeId, ring: f32) -> f32 {
        let arriving = self.trip.as_ref().is_some_and(|t| &t.to == id);
        if self.selection.contains(id) && !arriving { ring } else { 0.0 }
    }

    /// Gives the camera back and shows the title the link's text stood in for.
    fn end_trip(&mut self, cx: &mut Context<Self>) {
        if self.trip.take().is_some()
            && let Some(editor) = &self.editing
        {
            editor.body.update(cx, |body, cx| body.set_title_hidden(false, cx));
        }
        cx.notify();
    }

    /// Where the title of `id` is drawn right now: on its card, or on its page
    /// as the page grows out of the card.
    fn title_spot(&self, id: &NodeId, now: std::time::Instant, viewport: gpui::Size<Pixels>) -> Option<trip::Spot> {
        let node = self.node(id)?;
        let title = &self.layouts.get(id)?.1.title;
        let zoom = self.camera.zoom;
        let card = trip::Spot {
            origin: self.camera.to_screen(World { x: node.rect.x + space::M, y: node.rect.y + space::M }),
            size: title.style.size * zoom,
            line: title.style.line * zoom,
            weight: title.weight.0,
            tint: 1.0,
        };
        if self.paged_node() != Some(id) {
            return Some(card);
        }
        let openness = self.zen.openness(now);
        let sheet = zen::sheet(self.camera.rect_to_screen(node.rect), viewport, openness);
        let inset = point(px(space::L + crate::block_editor::TITLE_INSET), px(crate::block_editor::TITLE_TOP_BARE));
        let page = trip::Spot {
            origin: sheet.origin + inset,
            size: crate::block_editor::PAGE_TITLE.0.size,
            line: crate::block_editor::PAGE_TITLE.0.line,
            weight: crate::block_editor::PAGE_TITLE.1.0,
            tint: 1.0,
        };
        Some(card.toward(page, openness))
    }

    pub fn jump_to(&mut self, id: &NodeId, window: &mut Window, cx: &mut Context<Self>) {
        if self.node(id).is_none()
            && let Ok(Some(node)) = self.store.node(id)
        {
            // An inbox item has no place to fly to: its list is where it is.
            if node.board.is_inbox() {
                self.close_palette(window, cx);
                return self.open_inbox(cx);
            }
            self.switch_board(&node.board, window, cx);
        }
        if let Some(node) = self.node(id) {
            self.camera.center_on(node.rect, window.viewport_size());
            self.selection = BTreeSet::from([id.clone()]);
            self.raise(std::slice::from_ref(id));
        }
        self.close_palette(window, cx);
    }


    /// Whether a list or field lies over the canvas, which Escape closes before
    /// it drops the tool under it.
    fn list_open(&self) -> bool {
        self.popover.is_some()
            || self.arrange_open
            || self.palette.is_some()
            || self.app_menu.is_some()
            || matches!(self.thinking, Thinking::Choosing(_))
            || !matches!(self.board_menu, Menu::Closed)
    }

    fn escape(&mut self, _: &Escape, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.is_some() {
            self.close_settings(cx);
        } else if self.tool != Tool::Select && !self.list_open() {
            self.tool = Tool::Select;
            if matches!(self.interaction, Interaction::Placing { .. }) {
                self.interaction = Interaction::Idle;
            }
            cx.notify();
        } else if self.trip.is_some() {
            self.end_trip(cx);
        } else if self.label_editor.take().is_some() {
            self.focus.focus(window, cx);
            cx.notify();
        } else if !matches!(self.board_menu, Menu::Closed) {
            self.set_board_menu(Menu::Closed, window, cx);
        } else if self.app_menu.take().is_some() {
            cx.notify();
        } else if matches!(self.thinking, Thinking::Choosing(_)) {
            self.close_ask_field(window, cx);
        } else if self.palette.is_some() {
            self.close_palette(window, cx);
        } else if self.renaming_view.is_some() {
            self.renaming_view = None;
            self.focus.focus(window, cx);
            cx.notify();
        } else if std::mem::take(&mut self.arrange_open) | self.popover.take().is_some() {
            cx.notify();
        } else if self.editing.is_some() {
            self.leave_editing(window, cx);
        } else {
            self.interaction = Interaction::Idle;
            self.selection.clear();
            self.selected_edge = None;
            cx.notify();
        }
    }

    fn delete_selected(&mut self, _: &DeleteSelected, window: &mut Window, cx: &mut Context<Self>) {
        // Edit ▸ Delete reaches here even while a note is open for writing.
        if self.typing_in_field() || self.editing.is_some() {
            return;
        }
        self.delete_selection(window, cx);
    }

    /// Deletes the selected edge, or else the selected nodes, as one undo step.
    pub fn delete_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((from, to)) = self.selected_edge.take() {
            self.record(&[from.clone(), to.clone()], window, cx, |store| store.disconnect(&from, &to).map(|_| vec![]));
            return;
        }
        let doomed: Vec<NodeId> = std::mem::take(&mut self.selection).into_iter().collect();
        self.record(&doomed, window, cx, |store| doomed.iter().try_for_each(|id| store.delete_node(id)).map(|_| vec![]));
    }

    /// The palette, the question menu, a label or a board name has the keyboard, or Settings
    /// covers the canvas. Keys an input passes on still reach the canvas bindings, which must
    /// leave them alone.
    fn typing_in_field(&self) -> bool {
        self.settings.is_some()
            || self.palette.is_some()
            || matches!(self.thinking, Thinking::Choosing(_))
            || self.label_editor.is_some()
            || matches!(self.board_menu, Menu::Renaming { .. })
    }

    fn edit_selected(&mut self, _: &EditSelected, window: &mut Window, cx: &mut Context<Self>) {
        if self.typing_in_field() {
            return;
        }
        if let Some((from, to)) = self.selected_edge.clone()
            && self.editing.is_none()
        {
            return self.edit_label(from, to, window, cx);
        }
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
        self.record(&[a.clone(), b.clone()], window, cx, |store| {
            if linked { store.disconnect(&a, &b) } else { store.connect(&a, &b, None) }.map(|_| vec![])
        });
    }

    /// Frames the selection in a new group and puts the cursor in its name.
    /// What lining up the selection moves, one unit per selected node, each
    /// with the nodes it frames. A node framed by a selected group moves with
    /// the group, not on its own.
    fn arrange_units(&self) -> Vec<(Rect, Vec<NodeId>)> {
        let selected: Vec<&Node> = self.graph.nodes.iter().filter(|n| self.selection.contains(&n.id)).collect();
        selected
            .iter()
            .filter(|n| !selected.iter().any(|g| g.frames(n)))
            .map(|n| (n.rect, drag_set(&self.graph.nodes, &BTreeSet::from([n.id.clone()])).into_iter().collect()))
            .collect()
    }

    /// How many units the selection lines up as; the Arrange menu shows from two.
    pub fn arrange_count(&self) -> usize {
        self.arrange_units().len()
    }

    pub fn toggle_arrange(&mut self, cx: &mut Context<Self>) {
        let open = !self.arrange_open;
        self.close_popovers();
        self.arrange_open = open;
        cx.notify();
    }

    pub fn align_selection(&mut self, how: Align, window: &mut Window, cx: &mut Context<Self>) {
        let units = self.arrange_units();
        let moves = align::align(&units.iter().map(|(r, _)| *r).collect::<Vec<_>>(), how);
        self.line_up(&units, &moves, window, cx);
    }

    pub fn distribute_selection(&mut self, axis: Axis, window: &mut Window, cx: &mut Context<Self>) {
        let units = self.arrange_units();
        let moves = align::distribute(&units.iter().map(|(r, _)| *r).collect::<Vec<_>>(), axis);
        self.line_up(&units, &moves, window, cx);
    }

    /// Moves each unit and what it frames by its move, as one undo step.
    fn line_up(&mut self, units: &[(Rect, Vec<NodeId>)], moves: &[(f32, f32)], window: &mut Window, cx: &mut Context<Self>) {
        self.arrange_open = false;
        let mut placed: Vec<(NodeId, Rect)> = Vec::new();
        for ((_, ids), &(dx, dy)) in units.iter().zip(moves) {
            if (dx, dy) == (0., 0.) {
                continue;
            }
            for id in ids {
                if let Some(r) = self.node(id).map(|n| n.rect).filter(|_| !placed.iter().any(|(p, _)| p == id)) {
                    placed.push((id.clone(), Rect { x: r.x + dx, y: r.y + dy, ..r }));
                }
            }
        }
        if placed.is_empty() {
            return cx.notify();
        }
        let ids: Vec<NodeId> = placed.iter().map(|(id, _)| id.clone()).collect();
        self.record(&ids, window, cx, |store| placed.iter().try_for_each(|(id, rect)| store.set_rect(id, *rect)).map(|_| vec![]));
    }

    fn group_selected(&mut self, _: &GroupSelected, window: &mut Window, cx: &mut Context<Self>) {
        let rects: Vec<Rect> = self
            .graph
            .nodes
            .iter()
            .filter(|n| self.selection.contains(&n.id))
            .map(|n| n.rect)
            .collect();
        let Some(rect) = group_rect_around(&rects) else { return };
        let created = self.record(&[], window, cx, |store| Ok(vec![store.create_group("Group", rect)?.id]));
        if let Some(group) = created.first().cloned() {
            self.adopt(created, window, cx);
            self.start_editing(&group, window, cx);
        }
    }

    fn think_about_selection(&mut self, _: &ThinkAboutSelection, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_ask_field(window, cx);
    }

    /// The notes organizing would work on: the loose notes of the selection, or
    /// every loose note on the board when nothing is selected. A note is loose
    /// when no group frames it.
    fn loose_notes(&self) -> Vec<&Node> {
        let nodes = &self.graph.nodes;
        nodes
            .iter()
            .filter(|n| n.kind != NodeKind::Group)
            .filter(|n| self.selection.is_empty() || self.selection.contains(&n.id))
            .filter(|n| !nodes.iter().any(|g| g.frames(n)))
            .collect()
    }

    /// Whether the ask field offers to organize.
    pub fn can_organize(&self) -> bool {
        self.loose_notes().len() >= MIN_LOOSE
    }

    fn organize_by_topic(&mut self, _: &OrganizeByTopic, window: &mut Window, cx: &mut Context<Self>) {
        self.organize(window, cx);
    }

    /// Asks Claude to sort the loose notes in scope into topics; the answer lands in `organized`.
    pub fn organize(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing.is_some() || self.thinking.is_running() {
            return;
        }
        self.close_ask_field(window, cx);
        if self.typing_in_field() {
            return;
        }
        let loose = self.loose_notes();
        if loose.len() < MIN_LOOSE {
            return self.fail("Nothing loose to organize".into(), window, cx);
        }
        let ids: Vec<NodeId> = loose.iter().map(|n| n.id.clone()).collect();
        let request = Organize { notes: loose.iter().map(|n| source_of(n)).collect() };
        self.thinking = Thinking::Organizing { board: self.store.board().clone() };
        self.failure_timer = None;
        let organizer = self.organizer.clone();
        cx.spawn_in(window, async move |this, cx| {
            let answer = cx.background_executor().spawn(async move { organizer(&request) }).await;
            this.update_in(cx, |this, window, cx| this.organized(answer, ids, window, cx)).ok();
        })
        .detach();
        cx.notify();
    }

    /// What Claude found: the notes of each topic moved into a new group, all as one undo step.
    /// Nothing happens when the user has left the board meanwhile.
    fn organized(&mut self, answer: Result<Vec<Topic>>, ids: Vec<NodeId>, window: &mut Window, cx: &mut Context<Self>) {
        let Thinking::Organizing { board } = std::mem::replace(&mut self.thinking, Thinking::Idle) else { return };
        cx.notify();
        if &board != self.store.board() {
            return;
        }
        let topics = match answer {
            Ok(topics) => topics,
            Err(e) => {
                let message = format!("{e:#}").lines().next().unwrap_or_default().to_owned();
                return self.fail(message, window, cx);
            }
        };
        // Notes the user deleted while Claude ran are gone from their topics.
        let topics: Vec<(String, Vec<&Node>)> = topics
            .into_iter()
            .map(|t| (t.title, t.notes.iter().filter_map(|&i| self.node(ids.get(i)?)).collect::<Vec<_>>()))
            .filter(|(_, notes)| notes.len() >= 2)
            .collect();
        if topics.is_empty() {
            return self.fail("Claude found no topics".into(), window, cx);
        }
        let moved: Vec<NodeId> = topics.iter().flat_map(|(_, notes)| notes.iter().map(|n| n.id.clone())).collect();
        let stationary: Vec<Rect> =
            self.graph.nodes.iter().filter(|n| !moved.contains(&n.id)).map(|n| n.rect).collect();
        let current: Vec<Vec<Rect>> = topics.iter().map(|(_, notes)| notes.iter().map(|n| n.rect).collect()).collect();
        let arranged = arrange::arrange(&current, &stationary);
        let titles: Vec<String> = topics.iter().map(|(title, _)| title.clone()).collect();
        let note_ids: Vec<Vec<NodeId>> =
            topics.iter().map(|(_, notes)| notes.iter().map(|n| n.id.clone()).collect()).collect();
        let created = self.record(&moved, window, cx, |store| {
            for (ids, rects) in note_ids.iter().zip(&arranged.notes) {
                for (id, &rect) in ids.iter().zip(rects) {
                    store.set_rect(id, rect)?;
                }
            }
            let mut groups = Vec::new();
            for (title, &rect) in titles.iter().zip(&arranged.groups) {
                let group = store.create_group(title, rect)?;
                store.set_origin(&group.id, Origin::Claude)?;
                groups.push(group.id);
            }
            Ok(groups)
        });
        if created.is_empty() {
            return;
        }
        let topics = if created.len() == 1 { "topic" } else { "topics" };
        self.log_last_step(&format!("Organized {} notes into {} {topics}", moved.len(), created.len()), window, cx);
        self.adopt(created.clone(), window, cx);
        self.reveal(&[], &created, window, cx);
    }

    /// Opens the question menu over a non-empty selection; a second call closes it.
    /// Does nothing while a request is running or another field has the keyboard,
    /// and with nothing selected.
    pub fn toggle_ask_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.thinking, Thinking::Choosing(_)) {
            return self.close_ask_field(window, cx);
        }
        if self.editing.is_some()
            || self.typing_in_field()
            || self.selection.is_empty()
            || self.thinking.is_running()
        {
            return;
        }
        self.thinking = Thinking::Choosing(crate::ask_field::Field::new(window, cx));
        self.failure_timer = None;
        cx.notify();
    }

    pub fn close_ask_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.thinking, Thinking::Choosing(_)) {
            self.thinking = Thinking::Idle;
            self.focus.focus(window, cx);
            cx.notify();
        }
    }

    /// Enter in the question field: asks what was typed, or summarizes when nothing was.
    pub fn ask_typed_question(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Thinking::Choosing(field) = &self.thinking else { return };
        let text = field.input.read(cx).value().trim().to_owned();
        let question = if text.is_empty() { Question::Summary } else { Question::Free(text) };
        self.think(question, window, cx);
    }

    /// The notes linked to `sources`, either way round, on this board: what an
    /// answer needs to be asked about again. Sources and groups are left out.
    fn context_of(&self, sources: &[&Node]) -> Vec<Source> {
        let mut seen: BTreeSet<&NodeId> = sources.iter().map(|n| &n.id).collect();
        let mut context = Vec::new();
        for source in sources {
            let linked = self.graph.edges.iter().filter_map(|e| {
                if e.from == source.id { Some(&e.to) } else if e.to == source.id { Some(&e.from) } else { None }
            });
            for id in linked {
                if let Some(node) = self.node(id).filter(|n| n.kind != NodeKind::Group)
                    && seen.insert(&node.id)
                {
                    context.push(source_of(node));
                }
            }
        }
        context
    }

    /// Asks `question` about the selection in the background; the answer lands in `thought`.
    /// When only groups are selected they are the subject: the notes link from them.
    pub fn think(&mut self, question: Question, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.thinking, Thinking::Choosing(_)) {
            return;
        }
        self.close_ask_field(window, cx);
        let ids = drag_set(&self.graph.nodes, &self.selection);
        let sources: Vec<&Node> =
            self.graph.nodes.iter().filter(|n| ids.contains(&n.id) && n.kind != NodeKind::Group).collect();
        let selected: Vec<&Node> = self.graph.nodes.iter().filter(|n| self.selection.contains(&n.id)).collect();
        let only_groups = !selected.is_empty() && selected.iter().all(|n| n.kind == NodeKind::Group);
        if sources.is_empty() {
            if only_groups {
                self.fail("This group is empty".into(), window, cx);
            }
            return cx.notify();
        }
        let rects: Vec<Rect> = selected.iter().map(|n| n.rect).collect();
        // Selected groups are already frames; padding them again would push the notes away.
        let anchor = if only_groups { rects.iter().copied().reduce(crate::camera::union) } else { group_rect_around(&rects) };
        let Some(anchor) = anchor else { return cx.notify() };
        let (groups, from) = if only_groups {
            (selected.iter().map(|n| n.title.clone()).collect(), selected.iter().map(|n| n.id.clone()).collect())
        } else {
            (Vec::new(), sources.iter().map(|n| n.id.clone()).collect())
        };
        let label = question.label();
        let ask = Ask {
            question,
            groups,
            context: self.context_of(&sources),
            sources: sources.iter().map(|n| source_of(n)).collect(),
        };
        self.thinking = Thinking::Running {
            board: self.store.board().clone(),
            anchor,
            sources: sources.iter().map(|n| n.id.clone()).collect(),
            from,
            label,
        };
        let thinker = self.thinker.clone();
        cx.spawn_in(window, async move |this, cx| {
            let answer = cx.background_executor().spawn(async move { thinker(&ask) }).await;
            this.update_in(cx, |this, window, cx| this.thought(answer, window, cx)).ok();
        })
        .detach();
        cx.notify();
    }

    /// What Claude said: new notes beside the selection as one undo step, or a
    /// message over the dock.
    fn thought(&mut self, answer: Result<Vec<Thought>>, window: &mut Window, cx: &mut Context<Self>) {
        let Thinking::Running { board, anchor, from, label, .. } =
            std::mem::replace(&mut self.thinking, Thinking::Idle)
        else {
            return;
        };
        let placed = answer.and_then(|thoughts| {
            let sizes = thought_sizes(&thoughts, from.len(), window, cx);
            let anchor = clear_of_label(anchor, &label, from.len(), window, cx);
            if &board == self.store.board() {
                let mut error = None;
                let created = self.record(&from, window, cx, |store| {
                    place(store, anchor, &thoughts, &sizes, &from, &label).inspect_err(|e| error = Some(format!("{e:#}")))
                        .or(Ok(Vec::new()))
                });
                return match error {
                    Some(e) => Err(anyhow::anyhow!(e)),
                    None => {
                        if !created.is_empty() {
                            self.log_last_step(&format!("Answered “{label}”"), window, cx);
                        }
                        Ok(created)
                    }
                };
            }
            // The user left the board meanwhile: write there so nothing is lost.
            let mut store = Store::open(self.store.dir())?;
            store.use_board(&board)?;
            place(&store, anchor, &thoughts, &sizes, &from, &label)?;
            Ok(Vec::new())
        });
        match placed {
            Ok(created) if created.is_empty() => {}
            Ok(created) => {
                let new_notes = created.clone();
                self.adopt(created, window, cx);
                self.reveal(&from, &new_notes, window, cx);
            }
            Err(e) => {
                let message = format!("{e:#}").lines().next().unwrap_or_default().to_owned();
                self.fail(message, window, cx);
            }
        }
        cx.notify();
    }

    /// Shows `message` over the dock for a few seconds.
    fn fail(&mut self, message: String, window: &mut Window, cx: &mut Context<Self>) {
        self.thinking = Thinking::Failed(message);
        self.clear_failure_after(FAILURE_SHOWN, window, cx);
    }

    fn clear_failure_after(&mut self, delay: Duration, window: &mut Window, cx: &mut Context<Self>) {
        self.failure_timer = Some(self.after(delay, window, cx, |this, _, cx| {
            if matches!(this.thinking, Thinking::Failed(_)) {
                this.thinking = Thinking::Idle;
                cx.notify();
            }
        }));
    }

    /// Keeps the failure up while the pointer is `over` it, and for a moment after.
    pub fn hold_failure(&mut self, over: bool, window: &mut Window, cx: &mut Context<Self>) {
        if over {
            self.failure_timer = None;
        } else if matches!(self.thinking, Thinking::Failed(_)) {
            self.clear_failure_after(FAILURE_LINGERS, window, cx);
        }
    }

    /// Logs the step `record` just pushed as Claude's and marks what it left,
    /// as `absorb_activity` would. It is in `history` already, so
    /// `absorb_activity` must not take it in again.
    fn log_last_step(&mut self, summary: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(step) = self.history.last() else { return };
        match self.store.log_activity(&step.board, summary, &step.before, &step.after) {
            Ok(seq) => self.seen_activity = seq,
            Err(e) => eprintln!("brain: logging activity: {e:#}"),
        }
        let left = step.after.present();
        self.mark_fresh(left, window, cx);
    }

    /// Brings the sources and the notes made from them into view, gliding
    /// there, or jumping when the user wants less motion.
    fn reveal(&mut self, sources: &[NodeId], created: &[NodeId], window: &mut Window, cx: &mut Context<Self>) {
        let rects = self.graph.nodes.iter().filter(|n| sources.contains(&n.id) || created.contains(&n.id)).map(|n| n.rect);
        let Some(all) = rects.reduce(crate::camera::union) else { return };
        let mut to = self.camera;
        if to.reveal(all, window.viewport_size(), top_bar::HEIGHT, bottom_bar::HEIGHT) {
            self.glide_to(to, window, cx);
        }
    }

    /// Moves the camera to `to`, gliding there, or jumping when the user wants
    /// less motion. A glide already under way turns toward `to` at its speed.
    fn glide_to(&mut self, to: Camera, window: &mut Window, cx: &mut Context<Self>) {
        if cx.reduce_motion() {
            self.glide = None;
            self.camera = to;
            return;
        }
        if let Some(glide) = &mut self.glide
            && glide.applied == self.camera
        {
            glide.flight.aim(to, window.viewport_size());
            return;
        }
        let task = cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(GLIDE_FRAME).await;
                let more = this.update_in(cx, |this, window, cx| this.glide_step(window, cx));
                if !more.unwrap_or(false) {
                    break;
                }
            }
        });
        self.glide = Some(Glide {
            flight: Flight::new(self.camera, to, window.viewport_size()),
            stepped: cx.background_executor().now(),
            applied: self.camera,
            _task: task,
        });
    }

    /// One frame of the glide. Returns whether another is due: not once it has
    /// landed, nor once the camera is no longer where the glide left it.
    fn glide_step(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(glide) = &mut self.glide else { return false };
        if self.camera != glide.applied {
            self.glide = None;
            return false;
        }
        let now = cx.background_executor().now();
        glide.flight = glide.flight.step(now.saturating_duration_since(glide.stepped).as_secs_f32());
        glide.stepped = now;
        let landed = glide.flight.has_landed();
        self.camera = glide.flight.camera(window.viewport_size());
        glide.applied = self.camera;
        if landed {
            self.glide = None;
        }
        cx.notify();
        !landed
    }

    /// Whether the Ask Claude button is lit: something is selected, or a
    /// request is open, running or failed.
    pub(crate) fn ask_ready(&self) -> bool {
        !self.selection.is_empty() || !matches!(self.thinking, Thinking::Idle)
    }

    /// Clipboard image bytes become an image, copied files become what a drop
    /// of them would, an image's url downloads it, any other url is a link,
    /// and other text is a note.
    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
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
        if let Some(files) = files.filter(|_| image.is_none()) {
            return self.add_files(files.paths(), center, window, cx);
        }
        if image.is_none() && text.is_none() {
            return;
        }
        let created = self.record(&[], window, cx, |store| {
            let node = if let Some(image) = image {
                store.create_image(&image.bytes, image.format.extension(), top_left(IMAGE_SIZE))
            } else {
                let text = text.expect("checked above");
                if is_url(&text) && image_extension(&text).is_some() {
                    store.create_image_url(&text, top_left(IMAGE_SIZE))
                } else if is_url(&text) {
                    store.create_link(&text, None, "", top_left(LINK_SIZE))
                } else {
                    store.create_note("", &text, top_left(NOTE_SIZE))
                }
            };
            Ok(vec![node?.id])
        });
        self.adopt(created, window, cx);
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
        let created = self.record(&[], window, cx, |store| {
            let mut x = at.x;
            let mut created = Vec::new();
            for path in paths {
                match create_from_file(store, path, (x, at.y)) {
                    Ok(node) => {
                        x += node.rect.w + FILE_ROW_GAP;
                        created.push(node.id);
                    }
                    Err(e) => eprintln!("brain: adding {}: {e:#}", path.display()),
                }
            }
            Ok(created)
        });
        self.adopt(created, window, cx);
    }

    /// Shows nodes this view just created: loaded, selected and on top.
    fn adopt(&mut self, created: Vec<NodeId>, window: &mut Window, cx: &mut Context<Self>) {
        self.reload(window, cx);
        self.selected_edge = None;
        self.raise(&created);
        self.selection = created.into_iter().collect();
    }

    /// Glides out to everything, as the minimap and views do, so the user
    /// sees where the overview came from.
    fn fit_all(&mut self, _: &FitAll, window: &mut Window, cx: &mut Context<Self>) {
        let mut to = self.camera;
        to.fit(self.graph.nodes.iter().map(|n| n.rect), window.viewport_size());
        self.glide_to(to, window, cx);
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

    /// Glides back to 100% around the middle of the window.
    pub fn reset_zoom(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let viewport = window.viewport_size();
        let mut to = self.camera;
        to.zoom_around(point(viewport.width / 2., viewport.height / 2.), 1.0 / to.zoom);
        self.glide_to(to, window, cx);
        cx.notify();
    }

    pub fn fit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.fit_all(&FitAll, window, cx);
    }

    pub fn toggle_shortcuts(&mut self, cx: &mut Context<Self>) {
        self.toggle_popover(Popover::Shortcuts, cx);
    }

    pub fn toggle_views(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_renaming_view(window, cx);
        self.toggle_popover(Popover::Views, cx);
    }

    /// Glides to the view in `slot`; does nothing when the slot is empty.
    pub fn go_to_view(&mut self, slot: u8, window: &mut Window, cx: &mut Context<Self>) {
        let Some(to) = self.views.iter().find(|v| v.slot == slot).map(|v| views::camera_for(v, window.viewport_size()))
        else {
            return;
        };
        self.finish_renaming_view(window, cx);
        self.end_trip(cx);
        self.close_popover(Popover::Views);
        self.view_at = Some(slot);
        self.glide_to(to, window, cx);
        cx.notify();
    }

    fn step_views(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(slot) = views::step(&self.views, self.view_at, back) {
            self.go_to_view(slot, window, cx);
        }
    }

    /// Saves where the window looks into `slot`, keeping the name of a view already there.
    pub fn save_view(&mut self, slot: u8, window: &mut Window, cx: &mut Context<Self>) {
        let view = views::here(slot, String::new(), self.camera, window.viewport_size());
        let board = self.store.board().clone();
        self.write_untracked(window, cx, |store| store.save_view(&board, &view));
        self.view_at = Some(slot);
    }

    /// Saves where the window looks into the first free slot and names it.
    pub fn save_new_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(slot) = views::free_slot(&self.views) else { return };
        self.save_view(slot, window, cx);
        self.start_renaming_view(slot, window, cx);
    }

    pub fn start_renaming_view(&mut self, slot: u8, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_renaming_view(window, cx);
        let Some(view) = self.views.iter().find(|v| v.slot == slot) else { return };
        let name = views::shown(&view.name, slot);
        self.renaming_view = Some(views::Renaming::new(slot, name, window, cx));
        cx.notify();
    }

    pub fn finish_renaming_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = self.renaming_view.take() else { return };
        let name = field.input.read(cx).value().trim().to_owned();
        let board = self.store.board().clone();
        self.write_untracked(window, cx, |store| store.rename_view(&board, field.slot, &name));
        self.focus.focus(window, cx);
    }

    pub fn delete_view(&mut self, slot: u8, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_renaming_view(window, cx);
        let board = self.store.board().clone();
        self.write_untracked(window, cx, |store| store.delete_view(&board, slot));
    }

    /// The minimap while it is on, the board has nodes and no page covers the canvas.
    fn minimap(&self, window: &Window, cx: &App) -> Option<Map> {
        if !minimap::is_shown(cx) || !self.zen.is_closed() {
            return None;
        }
        let content = self.graph.nodes.iter().map(|n| n.rect).reduce(crate::camera::union)?;
        let viewport = window.viewport_size();
        Some(Map::new(content, minimap::shown(self.camera, viewport), viewport))
    }

    pub fn toggle_minimap(&mut self, cx: &mut Context<Self>) {
        minimap::toggle(cx);
        cx.notify();
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.press_on_title_bar) {
            return;
        }
        self.popover = None;
        self.arrange_open = false;
        self.finish_renaming_view(window, cx);
        self.end_trip(cx);
        self.stop_editing(window, cx);
        self.finish_label(window, cx);
        if !matches!(self.board_menu, Menu::Closed) {
            self.finish_renaming_board(window, cx);
            self.board_menu = Menu::Closed;
        }
        self.focus.focus(window, cx);
        // GPUI focuses a focus-tracking element after its mouse-down listeners
        // run, which would steal focus back from an editor opened by this press.
        window.prevent_default();
        cx.notify();

        if event.button == MouseButton::Middle || self.space_held {
            self.interaction = Interaction::Panning { last: event.position };
            return;
        }
        if let Some(map) = self.minimap(window, cx).filter(|map| map.contains(event.position)) {
            let to = minimap::centered(self.camera, map.to_world(event.position), window.viewport_size());
            self.glide_to(to, window, cx);
            self.interaction = Interaction::Steering { map };
            return;
        }
        let p = self.camera.to_world(event.position);
        match self.tool {
            Tool::Note | Tool::Shape(_) => {
                self.interaction = Interaction::Placing { tool: self.tool, start: p, current: p };
                return;
            }
            Tool::Connector => {
                if let Some(from) = self.node_at(p) {
                    self.interaction = Interaction::Connecting { from, cursor: p };
                }
                return;
            }
            Tool::Select => {}
        }
        match self.hit(p) {
            Hit::ConnectHandle(from) => {
                self.interaction = Interaction::Connecting { from, cursor: p };
            }
            Hit::ResizeHandle(id) => {
                if let Some(origin) = self.node(&id).map(|n| n.rect) {
                    self.interaction = Interaction::Resizing { id, start: p, origin };
                }
            }
            Hit::Node(id) => {
                self.selected_edge = None;
                self.press_node(id, p, event, window, cx)
            }
            Hit::Empty if let Some((from, to)) = self.edge_at(p) => {
                self.selection.clear();
                self.selected_edge = Some((from.clone(), to.clone()));
                if event.click_count == 2 {
                    self.edit_label(from, to, window, cx);
                }
            }
            Hit::Empty if event.click_count == 2 => self.write_note_at((p.x - 20.0, p.y - 20.0), window, cx),
            Hit::Empty => {
                self.selected_edge = None;
                let base =
                    if event.modifiers.shift { self.selection.clone() } else { BTreeSet::new() };
                self.selection = base.clone();
                self.interaction = Interaction::Marquee { start: p, current: p, base };
            }
        }
    }

    /// Makes an empty note with its top left at `at` and opens it for writing.
    fn write_note_at(&mut self, at: (f32, f32), window: &mut Window, cx: &mut Context<Self>) {
        let created = self.record(&[], window, cx, |store| Ok(vec![store.create_note("", "", Some(at))?.id]));
        if let Some(id) = created.first() {
            self.raise(std::slice::from_ref(id));
            self.start_editing(id, window, cx);
        }
    }

    /// Makes `tool` the one a press uses. Picking a shape remembers its form for the dock.
    pub fn pick_tool(&mut self, tool: Tool, window: &mut Window, cx: &mut Context<Self>) {
        self.stop_editing(window, cx);
        self.close_popover(Popover::Shapes);
        if let Tool::Shape(form) = tool {
            self.last_form = form;
        }
        self.tool = tool;
        self.interaction = Interaction::Idle;
        cx.notify();
    }

    /// Makes the node a `Placing` gesture asked for: a click takes the kind's
    /// default size centered on the point, a drag the rect swept out. The tool
    /// is spent; the new node opens for its text.
    fn place(&mut self, tool: Tool, start: World, end: World, window: &mut Window, cx: &mut Context<Self>) {
        self.tool = Tool::Select;
        let dragged = (end.x - start.x).hypot(end.y - start.y) * self.camera.zoom >= PLACE_THRESHOLD;
        let (w, h) = if matches!(tool, Tool::Note) { NOTE_SIZE } else { SHAPE_SIZE };
        let rect = if dragged {
            let swept = rect_between(start, end);
            let min_w = if matches!(tool, Tool::Note) { MIN_NODE_SIZE.0 } else { MIN_SHAPE_SIZE };
            Rect { w: swept.w.max(min_w), h: swept.h.max(MIN_SHAPE_SIZE), ..swept }
        } else {
            Rect { x: start.x - w / 2.0, y: start.y - h / 2.0, w, h }
        };
        let created = self.record(&[], window, cx, |store| {
            let at = Some((rect.x, rect.y));
            let node = match tool {
                Tool::Shape(form) => store.create_shape(form, "", at)?,
                _ => store.create_note("", "", at)?,
            };
            store.set_rect(&node.id, rect)?;
            Ok(vec![node.id])
        });
        if let Some(id) = created.first() {
            self.raise(std::slice::from_ref(id));
            self.start_editing(id, window, cx);
        }
        cx.notify();
    }

    /// Colors every selected note and shape, as one undo step.
    pub fn apply_color(&mut self, color: Option<Hue>, window: &mut Window, cx: &mut Context<Self>) {
        let ids: Vec<NodeId> = self.selection.iter().cloned().collect();
        self.record(&ids, window, cx, |store| ids.iter().try_for_each(|id| store.set_color(id, color)).map(|_| vec![]));
    }

    /// Gives every selected shape `form`, as one undo step.
    pub fn apply_form(&mut self, form: Form, window: &mut Window, cx: &mut Context<Self>) {
        let ids: Vec<NodeId> = self
            .graph
            .nodes
            .iter()
            .filter(|n| self.selection.contains(&n.id) && matches!(n.kind, NodeKind::Shape { .. }))
            .map(|n| n.id.clone())
            .collect();
        self.record(&ids, window, cx, |store| ids.iter().try_for_each(|id| store.set_form(id, form)).map(|_| vec![]));
    }

    /// What the selection bar shows: only over notes and shapes, and only
    /// while nothing is being dragged or edited.
    fn selection_bar(&self) -> Option<selection_bar::Bar> {
        if self.selection.is_empty()
            || !matches!(self.interaction, Interaction::Idle)
            || self.editing.is_some()
            || self.label_editor.is_some()
            || self.selected_edge.is_some()
        {
            return None;
        }
        let nodes: Vec<&Node> = self.graph.nodes.iter().filter(|n| self.selection.contains(&n.id)).collect();
        if nodes.is_empty() || !nodes.iter().all(|n| matches!(n.kind, NodeKind::Note | NodeKind::Shape { .. })) {
            return None;
        }
        let around = nodes.iter().map(|n| self.camera.rect_to_screen(n.rect)).reduce(|a, b| a.union(&b))?;
        let first = nodes[0].color;
        let color = nodes.iter().all(|n| n.color == first).then_some(first);
        let forms: Vec<Form> = nodes.iter().filter_map(|n| if let NodeKind::Shape { form } = n.kind { Some(form) } else { None }).collect();
        let form = forms.first().copied().filter(|f| forms.iter().all(|g| g == f));
        Some(selection_bar::Bar { around, color, shapes: !forms.is_empty(), form })
    }

    fn new_note(&mut self, _: &NewNote, window: &mut Window, cx: &mut Context<Self>) {
        if self.typing_in_field() {
            return cx.propagate();
        }
        let viewport = window.viewport_size();
        let center = self.camera.to_world(point(viewport.width / 2., viewport.height / 2.));
        self.write_note_at((center.x - NOTE_SIZE.0 / 2., center.y - NOTE_SIZE.1 / 2.), window, cx);
    }

    fn press_node(
        &mut self,
        id: NodeId,
        p: World,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.modifiers.secondary(cx) {
            if self.missing.contains(&id) {
                return self.locate_file(&id, window, cx);
            }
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
            Interaction::DraggingNodes { start: p, pointer: p, origins, pressed: id, moved: false, guides: Vec::new() };
    }

    /// The canvas's own move listener: only while no gesture is live. A live
    /// gesture hears the pointer through the window (`gesture_mouse_move`),
    /// over the bars and outside the window too.
    fn hover_move(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.interaction, Interaction::Idle) {
            self.mouse_move(event, window, cx);
        }
    }

    fn hover_up(&mut self, event: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.interaction, Interaction::Idle) {
            self.mouse_up(event, window, cx);
        }
    }

    /// A move during a gesture, wherever the pointer is. Held near the
    /// window's edge, or past it, the camera follows (`edge_pan`).
    fn gesture_mouse_move(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.gesture_pointer = Some(event.clone());
        self.mouse_move(event, window, cx);
        if self.edge_pan.is_none() && self.edge_velocity(window) != Point::default() {
            self.start_edge_pan(window, cx);
        }
    }

    /// How fast the camera follows the held pointer, in screen px per second:
    /// nothing away from the edges, faster the deeper into EDGE_ZONE, and
    /// fastest past the window's edge. Only for gestures that carry something
    /// across the canvas.
    fn edge_velocity(&self, window: &Window) -> Point<Pixels> {
        let carries = matches!(
            self.interaction,
            Interaction::DraggingNodes { moved: true, .. }
                | Interaction::Marquee { .. }
                | Interaction::Connecting { .. }
                | Interaction::Resizing { .. }
                | Interaction::Placing { .. }
        );
        match &self.gesture_pointer {
            Some(event) if carries => edge_velocity(event.position, window.viewport_size()),
            _ => Point::default(),
        }
    }

    /// Moves the camera each frame while the held pointer stays near an edge,
    /// replaying its last move so what it carries stays under it.
    fn start_edge_pan(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let task = cx.spawn_in(window, async move |this, cx| {
            let mut last = cx.background_executor().now();
            loop {
                cx.background_executor().timer(GLIDE_FRAME).await;
                let now = cx.background_executor().now();
                let dt = now.saturating_duration_since(last).as_secs_f32();
                last = now;
                let more = this.update_in(cx, |this, window, cx| {
                    let v = this.edge_velocity(window);
                    if v == Point::default() {
                        this.edge_pan = None;
                        return false;
                    }
                    this.end_trip(cx);
                    this.glide = None;
                    // The canvas slides the other way, as if the pointer pulled the view along.
                    this.camera.pan(point(-v.x * dt, -v.y * dt));
                    if let Some(event) = this.gesture_pointer.clone() {
                        this.mouse_move(&event, window, cx);
                    }
                    cx.notify();
                    true
                });
                if !more.unwrap_or(false) {
                    break;
                }
            }
        });
        self.edge_pan = Some(task);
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
                let over_map = self.minimap(window, cx).is_some_and(|map| map.contains(event.position));
                let hovered = match self.hit(p) {
                    _ if over_map => None,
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
            Interaction::Steering { map } => {
                let to = minimap::centered(self.camera, map.to_world(event.position), window.viewport_size());
                if self.glide.is_some() {
                    self.glide_to(to, window, cx);
                } else {
                    self.camera = to;
                }
            }
            Interaction::DraggingNodes { start, pointer, origins, moved, guides, .. } => {
                let (mut dx, mut dy) = (p.x - start.x, p.y - start.y);
                if !*moved && dx.hypot(dy) * zoom < DRAG_THRESHOLD {
                    return;
                }
                *moved = true;
                *pointer = p;
                guides.clear();
                // Snaps to what is on screen; ⌃ moves freely.
                if !event.modifiers.control
                    && let Some(held) = origins.iter().map(|(_, r)| *r).reduce(crate::camera::union)
                {
                    let shown = minimap::shown(self.camera, window.viewport_size());
                    let others: Vec<Rect> = self
                        .graph
                        .nodes
                        .iter()
                        .filter(|n| !origins.iter().any(|(id, _)| *id == n.id) && crate::interaction::intersects(n.rect, shown))
                        .map(|n| n.rect)
                        .collect();
                    let (sx, sy, lines) = align::snap(Rect { x: held.x + dx, y: held.y + dy, ..held }, &others, SNAP_REACH / zoom);
                    (dx, dy) = (dx + sx, dy + sy);
                    *guides = lines;
                }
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
            Interaction::Placing { current, .. } => *current = p,
        }
        cx.notify();
    }

    fn mouse_up(&mut self, event: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        let p = self.camera.to_world(event.position);
        self.finish_interaction(p, window, cx);
    }

    /// What dropping the nodes in hand now would do to a group, once they
    /// have moved. Worked out from the board as it is, so a group Claude
    /// changes or deletes during the drag counts as it now stands.
    fn landing(&self) -> Option<Landing> {
        let Interaction::DraggingNodes { pointer, origins, moved: true, .. } = &self.interaction else { return None };
        let dragged = origins.iter().map(|(id, _)| id.clone()).collect();
        landing(&self.graph.nodes, &dragged, *pointer)
    }

    /// Whether the node wears the edge of something a gesture would land on:
    /// the far end of a connection, the group a drop joins, or a node its
    /// grown frame takes in.
    fn is_target(&self, id: &NodeId, landing: Option<&Landing>) -> bool {
        let connecting = matches!(self.interaction, Interaction::Connecting { .. });
        connecting && self.hovered.as_ref() == Some(id)
            || landing.is_some_and(|l| l.group == *id || l.joining.contains(id))
    }

    /// Ends the live gesture and writes its result through to the store.
    fn finish_interaction(&mut self, p: World, window: &mut Window, cx: &mut Context<Self>) {
        self.edge_pan = None;
        self.gesture_pointer = None;
        let landing = self.landing();
        match std::mem::replace(&mut self.interaction, Interaction::Idle) {
            Interaction::Idle | Interaction::Panning { .. } | Interaction::Marquee { .. } | Interaction::Steering { .. } => {}
            Interaction::DraggingNodes { origins, moved: true, .. } => {
                let mut moved: Vec<(NodeId, Rect)> = origins
                    .into_iter()
                    .filter_map(|(id, _)| {
                        let rect = self.node(&id)?.rect;
                        Some((id, rect))
                    })
                    .collect();
                moved.extend(landing.into_iter().flat_map(|l| l.grown));
                let ids: Vec<NodeId> = moved.iter().map(|(id, _)| id.clone()).collect();
                self.record(&ids, window, cx, |store| {
                    moved.iter().try_for_each(|(id, rect)| store.set_rect(id, *rect)).map(|_| vec![])
                });
            }
            Interaction::DraggingNodes { pressed, moved: false, .. } => {
                self.selection = BTreeSet::from([pressed]);
            }
            Interaction::Resizing { id, .. } => {
                if let Some(rect) = self.node(&id).map(|n| n.rect) {
                    self.record(std::slice::from_ref(&id), window, cx, |store| store.set_rect(&id, rect).map(|_| vec![]));
                }
            }
            Interaction::Placing { tool, start, .. } => self.place(tool, start, p, window, cx),
            Interaction::Connecting { from, .. } => {
                if self.tool == Tool::Connector {
                    self.tool = Tool::Select;
                }
                if let Some(to) = self.node_at(p).filter(|to| *to != from) {
                    self.record(&[from.clone(), to.clone()], window, cx, |store| store.connect(&from, &to, None).map(|_| vec![]));
                }
            }
        }
        cx.notify();
    }

    fn scroll(&mut self, event: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.end_trip(cx);
        let delta = event.delta.pixel_delta(window.line_height());
        if event.modifiers.secondary(cx) {
            self.camera.zoom_around(event.position, (f32::from(delta.y) * 0.005).exp());
        } else {
            self.camera.pan(delta);
        }
        cx.notify();
    }

    fn pinch(&mut self, event: &PinchEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.end_trip(cx);
        self.camera.zoom_around(event.position, 1.0 + event.delta);
        cx.notify();
    }

    fn key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let typing = self.editing.is_some() || self.typing_in_field();
        if event.keystroke.key == "space" && !typing && !self.space_held {
            self.space_held = true;
            cx.notify();
        }
    }

    /// The board, view and align keys belong to a field while one has the
    /// keyboard: ⌥ and a digit types a character there.
    fn leave_to_field(&self, cx: &mut Context<Self>) -> bool {
        let typing = self.editing.is_some() || self.typing_in_field();
        if typing {
            cx.propagate();
        }
        typing
    }

    fn switch_board_at(&mut self, action: &SwitchBoard, window: &mut Window, cx: &mut Context<Self>) {
        match self.boards.get(action.0).map(|b| b.id.clone()) {
            Some(board) => self.switch_board(&board, window, cx),
            None => cx.propagate(),
        }
    }

    /// Rebuilds the menu bar when the boards, the open board, the saved views
    /// or the minimap switch it lists have changed.
    fn sync_menu_bar(&mut self, cx: &mut Context<Self>) {
        let live = menus::Live {
            boards: self.boards.iter().map(|b| crate::boards::shown(&b.name)).collect(),
            board: self.boards.iter().position(|b| &b.id == self.store.board()),
            views: self.views.iter().map(|v| (v.slot, views::shown(&v.name, v.slot))).collect(),
            minimap: minimap::is_shown(cx),
        };
        if self.menu_bar.as_ref() != Some(&live) {
            cx.set_menus(menus::bar(&live));
            self.menu_bar = Some(live);
        }
    }

    fn key_up(&mut self, event: &KeyUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.key == "space" && self.space_held {
            self.space_held = false;
            cx.notify();
        }
    }


    /// The nodes kept at full strength while something is in focus; None when
    /// nothing dims.
    fn spotlight(&self) -> Option<BTreeSet<NodeId>> {
        if !self.zen.is_closed() || matches!(self.interaction, Interaction::Connecting { .. }) {
            return None;
        }
        let mut lit = drag_set(&self.graph.nodes, &self.selection);
        if let Some((from, to)) = &self.selected_edge {
            lit.extend([from.clone(), to.clone()]);
        }
        if lit.is_empty() {
            return None;
        }
        let neighbors: Vec<_> = self
            .graph
            .edges
            .iter()
            .filter_map(|e| match (lit.contains(&e.from), lit.contains(&e.to)) {
                (true, false) => Some(e.to.clone()),
                (false, true) => Some(e.from.clone()),
                _ => None,
            })
            .collect();
        lit.extend(neighbors);
        // Where a drop lands is in focus too, but not what it connects to.
        if let Some(landing) = self.landing() {
            lit.extend(drag_set(&self.graph.nodes, &BTreeSet::from([landing.group])));
            lit.extend(landing.joining);
        }
        Some(lit)
    }

    /// Edge wires with how strongly each is drawn, plus the live connection
    /// preview.
    fn curves(&self) -> Vec<Wire> {
        let spotlight = self.spotlight();
        let rects: HashMap<&NodeId, Rect> =
            self.graph.nodes.iter().map(|n| (&n.id, n.rect)).collect();
        let mut curves: Vec<_> = self
            .graph
            .edges
            .iter()
            .filter_map(|e| {
                let curve = edges::route(*rects.get(&e.from)?, *rects.get(&e.to)?);
                let picked = self.selected_edge.as_ref() == Some(&(e.from.clone(), e.to.clone()))
                    || self.trip.as_ref().is_some_and(|t| [&t.from, &t.to] == [&e.from, &e.to] || [&t.to, &t.from] == [&e.from, &e.to]);
                let lit = picked || self.selection.contains(&e.from) || self.selection.contains(&e.to);
                let typing = self.label_editor.as_ref().is_some_and(|l| l.from == e.from && l.to == e.to);
                let label = e.label.clone().filter(|_| !typing && (lit || !self.repeated_label(e)));
                let strength = match &spotlight {
                    _ if lit => Strength::Lit,
                    Some(s) if !(s.contains(&e.from) && s.contains(&e.to)) => Strength::Dimmed,
                    _ => Strength::Plain,
                };
                Some(Wire { curve, strength, label })
            })
            .collect();
        if let Interaction::Connecting { from, cursor } = &self.interaction
            && let Some(from) = rects.get(from)
        {
            let target = self.hovered.as_ref().and_then(|id| rects.get(id)).copied();
            let to = target.unwrap_or(Rect { x: cursor.x, y: cursor.y, w: 0.0, h: 0.0 });
            curves.push(Wire { curve: edges::route(*from, to), strength: Strength::Lit, label: None });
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

    fn edge_at(&self, p: World) -> Option<(NodeId, NodeId)> {
        let rects: HashMap<&NodeId, Rect> = self.graph.nodes.iter().map(|n| (&n.id, n.rect)).collect();
        let reach = EDGE_HIT / self.camera.zoom;
        self.graph
            .edges
            .iter()
            .filter_map(|e| {
                let distance = edges::route(*rects.get(&e.from)?, *rects.get(&e.to)?).distance_to(p);
                (distance <= reach).then(|| (distance, (e.from.clone(), e.to.clone())))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, edge)| edge)
    }

    fn edit_label(&mut self, from: NodeId, to: NodeId, window: &mut Window, cx: &mut Context<Self>) {
        let label = self.graph.edges.iter().find(|e| e.from == from && e.to == to).and_then(|e| e.label.clone());
        let input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Label").default_value(label.unwrap_or_default())
        });
        let _subscription = cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| match event {
            InputEvent::PressEnter { .. } | InputEvent::Blur => this.finish_label(window, cx),
            _ => {}
        });
        input.update(cx, |s, cx| {
            s.focus(window, cx);
            let all = 0..s.value().len();
            s.set_selections(vec![(all, false)], cx);
        });
        self.selected_edge = Some((from.clone(), to.clone()));
        self.label_editor = Some(LabelEditor { from, to, input, _subscription });
        cx.notify();
    }

    fn finish_label(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.label_editor.take() else { return };
        let label = editor.input.read(cx).value().trim().to_owned();
        let (from, to) = (editor.from, editor.to);
        let current = self.graph.edges.iter().find(|e| e.from == from && e.to == to).and_then(|e| e.label.clone());
        if current.unwrap_or_default() != label {
            self.record(&[from.clone(), to.clone()], window, cx, |store| {
                store.connect(&from, &to, Some(&label)).map(|_| vec![])
            });
        }
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn cursor(&self) -> CursorStyle {
        match self.interaction {
            Interaction::Panning { .. } | Interaction::Steering { .. } => CursorStyle::ClosedHand,
            Interaction::Resizing { .. } => CursorStyle::ResizeUpLeftDownRight,
            Interaction::Connecting { .. } => CursorStyle::Crosshair,
            Interaction::Placing { .. } => CursorStyle::Crosshair,
            _ if self.space_held => CursorStyle::OpenHand,
            _ if self.tool != Tool::Select => CursorStyle::Crosshair,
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

/// What each thought's note measures once its text is laid out, so the notes
/// are placed at the size `fit_cards` will give them.
fn thought_sizes(thoughts: &[Thought], sources: usize, window: &Window, cx: &App) -> Vec<(f32, f32)> {
    let edges = if sources <= MAX_EDGE_SOURCES { sources } else { 0 };
    thoughts
        .iter()
        .map(|t| {
            let key = LayoutKey {
                title: t.title.clone(),
                body: t.body.clone(),
                excerpt: String::new(),
                width: NOTE_SIZE.0,
                kind: CardKind::of(&NodeKind::Note),
                prominence: Prominence::from_edge_count(edges),
                editing: false,
                cover: None,
                origin: Origin::Claude,
            };
            (NOTE_SIZE.0, card_text::layout(&key, window, cx).height.unwrap_or(NOTE_SIZE.1))
        })
        .collect()
}

/// `anchor` stretched to the right by the edge label's pill, so the notes placed
/// beside it start past the label instead of under it. Unlabelled edges (too
/// many sources) need no room.
fn clear_of_label(anchor: Rect, label: &str, sources: usize, window: &Window, cx: &App) -> Rect {
    if label.is_empty() || sources > MAX_EDGE_SOURCES {
        return anchor;
    }
    let pill = card_text::text_width(label, text::XS, window, cx) + 2.0 * space::XXS;
    Rect { w: anchor.w + pill, ..anchor }
}

/// Writes `thoughts` as notes of the given `sizes` in free spots beside
/// `anchor`, linked from each of `sources` that still exists when there are
/// few enough to make sense of, each labelled with what was asked.
fn place(
    store: &Store,
    anchor: Rect,
    thoughts: &[Thought],
    sizes: &[(f32, f32)],
    sources: &[NodeId],
    label: &str,
) -> Result<Vec<NodeId>> {
    let mut occupied: Vec<Rect> = store.graph()?.nodes.iter().map(|n| n.rect).collect();
    let sources: Vec<&NodeId> =
        sources.iter().filter(|id| store.node(id).ok().flatten().is_some()).collect();
    let mut created = Vec::new();
    for (thought, &(w, h)) in thoughts.iter().zip(sizes) {
        let at = free_spot_near(&occupied, anchor, (w, h));
        let note = store.create_note(&thought.title, &thought.body, Some(at))?;
        store.set_origin(&note.id, Origin::Claude)?;
        store.set_height(&note.id, h)?;
        occupied.push(Rect { h, ..note.rect });
        if sources.len() <= MAX_EDGE_SOURCES {
            for source in &sources {
                if let Err(e) = store.connect(source, &note.id, Some(label)) {
                    eprintln!("brain: linking a thought: {e:#}");
                }
            }
        }
        created.push(note.id);
    }
    Ok(created)
}

fn source_of(n: &Node) -> Source {
    Source {
        title: n.title.clone(),
        body: n.body.clone(),
        link: match &n.kind {
            NodeKind::Link { url, .. } => Some(url.clone()),
            NodeKind::Image { url, .. } => url.clone(),
            NodeKind::File { path, .. } => Some(path.display().to_string()),
            NodeKind::Note | NodeKind::Group | NodeKind::Shape { .. } => None,
        },
    }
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

/// How often a glide steps: about 60 frames a second. Each step moves it by
/// the time that really passed, so a late frame does not slow it down.
const GLIDE_FRAME: Duration = Duration::from_millis(16);

/// A node made this many seconds or less before it is marked fresh counts as
/// new: Claude made it rather than changed it.
const BORN_WITHIN: i64 = 5;

/// How near the window's edge a held drag starts moving the camera.
const EDGE_ZONE: f32 = 40.0;
/// How fast the camera follows at the very edge and past it, in screen px per second.
const EDGE_SPEED: f32 = 900.0;

/// The camera's speed for a pointer held at `at`, per axis: zero outside
/// EDGE_ZONE, then growing with the square of how deep into it, so the first
/// pixels creep and the edge itself runs at EDGE_SPEED. Past the window's
/// edge it stays at EDGE_SPEED.
fn edge_velocity(at: Point<Pixels>, viewport: gpui::Size<Pixels>) -> Point<Pixels> {
    let axis = |at: f32, size: f32| {
        let depth = |into: f32| ((EDGE_ZONE - into) / EDGE_ZONE).clamp(0.0, 1.0).powi(2) * EDGE_SPEED;
        let (near, far) = (depth(at), depth(size - at));
        far - near
    };
    point(
        px(axis(f32::from(at.x), f32::from(viewport.width))),
        px(axis(f32::from(at.y), f32::from(viewport.height))),
    )
}

struct Glide {
    flight: Flight,
    stepped: std::time::Instant,
    /// The camera the last step set; a different one means the user moved it.
    applied: Camera,
    _task: Task<()>,
}

impl Render for Canvas {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.fit_cards(window, cx);
        self.sync_menu_bar(cx);
        if let Some(trip) = &self.trip {
            let now = cx.background_executor().now();
            self.camera = trip.camera(now, window.viewport_size());
            if trip.is_moving(now) {
                window.request_animation_frame();
            }
        }
        let arrange_count = self.arrange_count();
        let camera = self.camera;
        let c = style::colors(cx);
        let viewport = Bounds::new(Point::default(), window.viewport_size());
        let curves = self.curves();
        let detail = node_view::detail(camera.zoom);

        let labels: Vec<_> = curves
            .iter()
            .filter(|_| detail > 0.0)
            .filter_map(|w| Some((camera.to_screen(w.curve.midpoint()), w.label.clone()?, w.strength)))
            .map(|(at, label, strength)| {
                // A zero-size flex box centers its overflowing child on `at`.
                div().absolute().left(at.x).top(at.y).size_0().flex().items_center().justify_center().child(
                    div()
                        .flex_none()
                        .whitespace_nowrap()
                        .px(len(space::XS))
                        .py(len(space::XXS / 2.0))
                        .rounded_full()
                        .bg(c.popup)
                        .shadow(vec![style::ring_hairline(&c)])
                        .text_style(text::XS)
                        .text_color(c.neutral_7)
                        .opacity(detail * if strength == Strength::Dimmed { style::DIM_OPACITY } else { 1.0 })
                        .child(label),
                )
            })
            .collect();

        let material = crate::backdrop::chosen(cx);
        let backdrop = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                crate::backdrop::paint(material, &camera, bounds, &c, window);
                for Wire { curve, strength, .. } in &curves {
                    let (color, width) = match strength {
                        Strength::Lit => (c.color_1, 2.0),
                        Strength::Plain => (c.ink, 1.5),
                        Strength::Dimmed => (c.ink.opacity(style::DIM_OPACITY), 1.5),
                    };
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
        let landing = self.landing();
        let spotlight = self.spotlight();
        let mut cards = Vec::with_capacity(visible.len());
        let mut handles = Vec::new();
        let mut far = Vec::new();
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
                hide_title: self.trip.as_ref().is_some_and(|t| t.carries_text() && t.to == node.id),
                selected: self.selection.contains(&node.id),
                target: self.is_target(&node.id, landing.as_ref()),
                dimmed: spotlight.as_ref().is_some_and(|s| !s.contains(&node.id)),
                reading: self.thinking.reads(&node.id),
                fresh: self.fresh_look(node, cx),
                detail,
                missing: self.missing.contains(&node.id),
            };
            let editor = in_card.filter(|e| e.id == node.id);
            let in_group = || self.graph.nodes.iter().any(|g| g.kind == NodeKind::Group && g.id != node.id && g.frames(node));
            if editor.is_none() && detail < 1.0 {
                far.push(node_view::Far { node, bounds: *bounds, dimmed: chrome.dimmed, in_group: node.kind != NodeKind::Group && in_group() });
            }
            cards.push(node_view::render(node, *bounds, chrome, editor, layout, cx));
            if editor.is_none() && !connecting && self.shows_handles(&node.id) {
                handles.push(node_view::handles(*bounds, &c));
            }
        }
        // A title under a card must not cover another card. A group's frame
        // holds cards, so it does not count.
        let occupied: Vec<Bounds<Pixels>> =
            visible.iter().filter(|(n, _)| n.kind != NodeKind::Group).map(|(_, b)| *b).collect();
        let far_labels = node_view::far_marks(&far, &occupied, 1.0 - detail, window, cx);
        let now = cx.background_executor().now();
        let look = self.zen.look(now);
        // How much of the canvas the page covers: a discarded one lets go as it fades.
        let cover = look.openness * look.presence;
        let page = editing.as_ref().filter(|_| !self.zen.is_closed()).and_then(|editor| {
            let node = self.node(&editor.id)?;
            let card = camera.rect_to_screen(node.rect);
            let look = zen::Look { ring: self.page_ring(&editor.id, look.ring), ..look };
            // The card as the canvas draws it, laid on the sheet while it is near the card.
            let face = zen::shows_face(look.openness).then(|| {
                let chrome = Chrome { selected: false, target: false, hide_title: false, dimmed: false, reading: false, fresh: Fresh::No, detail: 1.0, missing: false };
                let at = Bounds::new(point(px(0.), px(0.)), card.size);
                node_view::render(node, at, chrome, None, &self.layouts[&node.id].1, cx)
            });
            let body = &editor.body;
            Some(zen::render(look, card, camera.zoom, face, body, viewport.size, cx))
        });
        if self.zen.is_moving() {
            window.request_animation_frame();
        }
        self.editing = editing;

        let label_field = self.label_editor.as_ref().and_then(|editor| {
            let rect = |id: &NodeId| self.node(id).map(|n| n.rect);
            let at = camera.to_screen(edges::route(rect(&editor.from)?, rect(&editor.to)?).midpoint());
            Some(
                div().absolute().left(at.x).top(at.y).size_0().flex().items_center().justify_center().child(
                    div()
                        .flex_none()
                        .w(px(180.))
                        .px(len(space::XS))
                        .py(len(space::XXS))
                        .rounded(len(style::RADII.xs))
                        .bg(c.popup)
                        .border_1()
                        .border_color(c.color_1)
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(gpui_component::input::Input::new(&editor.input).appearance(false).text_style(text::XS)),
                ),
            )
        });

        let map = self.minimap(window, cx).map(|map| {
            let steering = matches!(self.interaction, Interaction::Steering { .. });
            let shows = minimap::shown(camera, viewport.size);
            minimap::render(map, &self.graph.nodes, |n| self.selection.contains(&n.id), shows, steering, &c)
        });

        let ghost = self.trip.as_ref().and_then(|trip| {
            let now = cx.background_executor().now();
            trip.ghost(now, self.title_spot(&trip.to, now, viewport.size)?)
        });

        let guides: Vec<_> = match &self.interaction {
            Interaction::DraggingNodes { guides, .. } => guides
                .iter()
                .map(|g| {
                    let (a, b) = if g.vertical {
                        (World { x: g.at, y: g.from }, World { x: g.at, y: g.to })
                    } else {
                        (World { x: g.from, y: g.at }, World { x: g.to, y: g.at })
                    };
                    let (a, b) = (camera.to_screen(a), camera.to_screen(b));
                    let line = div().absolute().left(a.x).top(a.y).bg(c.color_1);
                    if g.vertical { line.w(px(1.)).h(b.y - a.y) } else { line.h(px(1.)).w(b.x - a.x) }
                })
                .collect(),
            _ => Vec::new(),
        };

        // The frames a drop would grow, at the size they would take.
        let growing: Vec<_> = landing
            .iter()
            .flat_map(|l| &l.grown)
            .map(|(_, rect)| crate::shape::ghost(None, camera.rect_to_screen(*rect), &c))
            .collect();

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

        let placing = match &self.interaction {
            Interaction::Placing { tool, start, current }
                if (current.x - start.x).hypot(current.y - start.y) * camera.zoom >= PLACE_THRESHOLD =>
            {
                let form = if let Tool::Shape(form) = tool { Some(*form) } else { None };
                Some(crate::shape::ghost(form, camera.rect_to_screen(rect_between(*start, *current)), &c))
            }
            _ => None,
        };
        let bar = self.selection_bar().map(|bar| selection_bar::render(&bar, viewport.size, &c, cx));

        let mut root = div()
            .size_full()
            .relative()
            .overflow_hidden()
            .bg(c.canvas)
            .text_color(c.neutral_10)
            .font_features(style::features())
            .cursor(self.cursor())
            .track_focus(&self.focus)
            .key_context(CONTEXT)
            .on_action(cx.listener(Self::escape))
            .on_action(cx.listener(Self::delete_selected))
            .on_action(cx.listener(Self::edit_selected))
            .on_action(cx.listener(Self::connect_selected))
            .on_action(cx.listener(Self::group_selected))
            .on_action(cx.listener(Self::think_about_selection))
            .on_action(cx.listener(Self::organize_by_topic))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::new_note))
            .on_action(cx.listener(|this, action: &PickTool, window, cx| {
                // A letter typed into any field is the field's.
                if this.editing.is_some() || this.typing_in_field() || this.renaming_view.is_some() {
                    return cx.propagate();
                }
                this.pick_tool(action.0, window, cx);
            }))
            .on_action(cx.listener(Self::fit_all))
            .on_action(cx.listener(|this, _: &ZoomIn, window, cx| this.zoom_by(bottom_bar::ZOOM_STEP, window, cx)))
            .on_action(cx.listener(|this, _: &ZoomOut, window, cx| this.zoom_by(1.0 / bottom_bar::ZOOM_STEP, window, cx)))
            .on_action(cx.listener(|this, _: &ActualSize, window, cx| this.reset_zoom(window, cx)))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::toggle_palette))
            .on_action(cx.listener(|this, _: &ToggleInbox, _, cx| this.toggle_inbox(cx)))
            .on_action(cx.listener(|this, _: &ToggleActivity, _, cx| this.toggle_activity(cx)))
            .on_action(cx.listener(|this, _: &ToggleTrash, _, cx| this.toggle_trash(cx)))
            .on_action(cx.listener(|this, _: &ToggleViews, window, cx| this.toggle_views(window, cx)))
            .on_action(cx.listener(|this, _: &ToggleShortcuts, _, cx| this.toggle_shortcuts(cx)))
            .on_action(cx.listener(|this, _: &ToggleSettings, _, cx| this.toggle_settings(cx)))
            .on_action(cx.listener(|this, _: &ToggleMinimap, _, cx| this.toggle_minimap(cx)))
            .on_action(cx.listener(|this, _: &NewBoard, window, cx| this.new_board(window, cx)))
            .on_action(cx.listener(|this, _: &RenameBoard, window, cx| this.start_renaming_board(window, cx)))
            .on_action(cx.listener(|this, _: &DeleteBoard, window, cx| {
                if this.boards.len() > 1 {
                    this.set_board_menu(Menu::ConfirmDelete, window, cx);
                }
            }))
            .on_action(cx.listener(|this, action: &ExportAs, window, cx| this.export(action.0, window, cx)))
            .on_action(cx.listener(Self::switch_board_at))
            .on_action(cx.listener(|this, action: &GoToView, window, cx| {
                if !this.leave_to_field(cx) {
                    this.go_to_view(action.0, window, cx);
                }
            }))
            .on_action(cx.listener(|this, action: &SaveView, window, cx| {
                if !this.leave_to_field(cx) {
                    this.save_view(action.0, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &PreviousView, window, cx| {
                if !this.leave_to_field(cx) {
                    this.step_views(true, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &NextView, window, cx| {
                if !this.leave_to_field(cx) {
                    this.step_views(false, window, cx);
                }
            }))
            .on_action(cx.listener(|this, action: &AlignSelection, window, cx| {
                if !this.leave_to_field(cx) {
                    this.align_selection(action.0, window, cx);
                }
            }))
            .on_action(cx.listener(|this, action: &DistributeSelection, window, cx| this.distribute_selection(action.0, window, cx)))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_action(cx.listener(|this, _: &MoveUp, _, cx| this.palette_move(false, cx)))
            .on_action(cx.listener(|this, _: &MoveDown, _, cx| this.palette_move(true, cx)))
            .on_key_down(cx.listener(Self::key_down))
            .on_key_up(cx.listener(Self::key_up))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::mouse_down))
            .on_mouse_move(cx.listener(Self::hover_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::hover_up))
            .on_mouse_up(MouseButton::Middle, cx.listener(Self::hover_up))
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
            }))
            .on_drop(cx.listener(|this, drag: &InboxDrag, window, cx| {
                let at = this.camera.to_world(window.mouse_position());
                this.place_inbox_item(&drag.0, Some(at), window, cx);
            }));
        root.interactivity().on_pinch(cx.listener(Self::pinch));

        // While a gesture is live it hears the pointer wherever it goes: over
        // the bars and past the window's edge, where macOS keeps sending a
        // held button's moves and its release.
        let this = cx.entity().downgrade();
        let gesture = canvas(|_, _, _| {}, move |_, _, window, _| {
            let moves = this.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                if phase == gpui::DispatchPhase::Bubble {
                    moves.update(cx, |canvas, cx| {
                        if !matches!(canvas.interaction, Interaction::Idle) {
                            canvas.gesture_mouse_move(event, window, cx);
                        }
                    }).ok();
                }
            });
            let ups = this.clone();
            window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                if phase == gpui::DispatchPhase::Bubble && matches!(event.button, MouseButton::Left | MouseButton::Middle) {
                    ups.update(cx, |canvas, cx| {
                        if !matches!(canvas.interaction, Interaction::Idle) {
                            canvas.mouse_up(event, window, cx);
                        }
                    }).ok();
                }
            });
        })
        .absolute()
        .size_0();

        root.child(gesture).child(backdrop)
            .child(zoomed(
                px(style::BASE_REM * camera.zoom),
                // Labels go above the cards: one hidden behind an unrelated node
                // reads as missing.
                div().absolute().size_full().children(cards).children(labels),
            ))
            .children(far_labels)
            .children(handles)
            .children(guides)
            .children(growing)
            .children(marquee)
            .children(placing)
            .when(self.graph.nodes.is_empty(), |el| {
                el.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_style(text::S)
                        .text_color(c.ink)
                        .child(format!("Double-click anywhere to write a note, or paste a link with {}", crate::keys::label("⌘V"))),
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
                        .children(map)
                        .children(bar)
                        .child(bottom_bar::render(
                            Shows {
                                popover: self.popover,
                                tool: self.tool,
                                last_form: self.last_form,
                                thinking: &self.thinking,
                                ask_ready: self.ask_ready(),
                                views: &self.views,
                                renaming: self.renaming_view.as_ref(),
                                arrange: (arrange_count >= 2).then_some(bottom_bar::Arrange { open: self.arrange_open, count: arrange_count }),
                                zoom: camera.zoom,
                                minimap: minimap::is_shown(cx),
                            },
                            viewport.size,
                            cx,
                        ))
                        .child(top_bar::render(self, viewport.size.width, cx))
                        .children(crate::trays::overlay(self, viewport.size, cx)),
                )
            })
            .children(ghost.map(|(label, g)| {
                let tint = |a: f32, b: f32| a + (b - a) * g.tint;
                let color = Hsla {
                    h: c.color_1.h,
                    s: tint(c.color_1.s, c.neutral_10.s),
                    l: tint(c.color_1.l, c.neutral_10.l),
                    a: tint(c.color_1.a, c.neutral_10.a),
                };
                div()
                    .absolute()
                    .left(g.origin.x)
                    .top(g.origin.y)
                    .whitespace_nowrap()
                    .text_size(px(g.size))
                    .line_height(px(g.line))
                    .font_weight(gpui::FontWeight(g.weight))
                    .text_color(color)
                    .child(label)
            }))
            .children(label_field)
            .children(self.palette.as_ref().map(|p| palette::render(p, self.search_bounds.get(), cx)))
            .children(self.settings.as_ref().map(|s| crate::settings::render(s, cx)))
            .children(crate::boards::overlay(self, cx))
            .children(crate::app_menu::overlay(self, viewport.size, window, cx))
            .children(match &self.thinking {
                Thinking::Choosing(field) => Some(crate::ask_field::render(field, self.can_organize(), cx)),
                _ => None,
            })
    }
}

#[cfg(test)]
#[path = "canvas_tests.rs"]
mod tests;
