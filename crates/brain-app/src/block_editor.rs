//! The body of a note while it is edited: one text input per block.
//!
//! `blocks::Doc` owns the content and the editing rules. This view keeps an
//! input per block in step with it, and hands the doc the keys that mean
//! something between blocks before the focused input sees them.

use crate::blocks::{Block, BlockId, Caret, Command, Doc, Kind, Place, Row, SlashItem, Turn, link_matches, link_start, slash_matches};
use crate::card_text::{self, CHECKBOX, CODE_PAD, COVER_ASPECT, Marker};
use crate::node_view;
use crate::toolbar::{Highlight, MENU_PADDING, MENU_WIDTH, menu_heading, menu_row, menu_surface, on_row};
use crate::style::{
    self, Colors, DRAG_OPACITY, DROP_LINE, ICON_DOTS_SIX_VERTICAL, ICON_X, TextStyle, Typography as _, len, space, text, weight,
};
use crate::zoomed::zoomed;
use gpui::{
    App, AppContext as _, Bounds, ClipboardEntry, Context, Div, DragMoveEvent, Entity, EventEmitter, ExternalPaths,
    Focusable as _, FontWeight, InteractiveElement as _, IntoElement, MouseButton, ParentElement as _,
    ObjectFit, PathPromptOptions, Pixels, Point, Render, StyledImage as _, Anchor, ScrollHandle, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, actions, anchored, deferred, div, img, point, prelude::FluentBuilder as _, px,
    svg,
};
use gpui_component::input::{
    Backspace, Delete, Enter, Escape, IndentInline, InlineToken, Input, InputContent, InputEvent, InputState,
    MoveDown, MoveLeft, MoveRight, MoveUp, OutdentInline, Paste, Textarea, TextareaState,
};
use gpui_component::{ActiveTheme as _, Sizable as _};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

actions!(blocks, [MoveBlockUp, MoveBlockDown]);

const CONTEXT: &str = "Blocks";
const PLACEHOLDER: &str = "Type '/' for commands";
/// The grip's hit box: a bit taller than wide, like the handle beside a Notion block.
const GRIP_W: f32 = space::S;
/// Left of every row, where its grip shows, and the gap that keeps it off the text.
pub const GUTTER: f32 = GRIP_W + space::XXS;
/// gpui-component pads an xsmall input's text this far from its left edge.
pub const TITLE_INSET: f32 = 4.0;
/// A note's title on its page: above every heading in the body.
pub const PAGE_TITLE: (TextStyle, FontWeight) = (text::L, weight::HEAVY);
/// The page's padding around its text, on the editor so a cover can reach the
/// sheet's edges: the scroll clips at its padding box, not inside it. The left
/// keeps room for the grips, so the text starts PAGE_PAD from the edge.
const PAGE_PAD: f32 = space::L;
/// How strong "Add cover" shows until the page's head is pointed at.
const COVER_ADD_REST: f32 = 0.5;
/// "Add cover" and the buttons on a cover: round pills a line of small text tall.
const PILL_H: f32 = text::XS.line + space::XXS;
const PILL_PAD: f32 = space::XS;
/// How far "Add cover" sits in from the page's top and left edges. Its
/// background bleeds left by its padding, so its icon lines up with the
/// title's text; it sits as far down as in.
const COVER_ADD_INSET: f32 = PAGE_PAD + TITLE_INSET - PILL_PAD;
/// The page's corner radius: concentric with "Add cover" in its corner, the
/// inset plus the pill's own radius. Zen draws the sheet with it.
pub const PAGE_RADIUS: f32 = COVER_ADD_INSET + PILL_H / 2.0;
/// Where a bare page's title starts, from the sheet's top: under the row
/// "Add cover" sits on.
pub const TITLE_TOP_BARE: f32 = COVER_ADD_INSET + PILL_H + space::XS;
/// The bar of buttons on a cover, round around its round pills.
const COVER_BAR_PAD: f32 = space::XXS;
/// The bar sits in the page's top-right corner, concentric with it.
const COVER_BAR_INSET: f32 = PAGE_RADIUS - (PILL_H / 2.0 + COVER_BAR_PAD);
/// The tray's pictures: three to a row, each the cover's own shape, so a tile
/// shows the crop the cover will have.
const TRAY_COLUMNS: usize = 3;
const TILE_W: f32 = 126.0;
const TILE_H: f32 = TILE_W / COVER_ASPECT;
const TRAY_PAD: f32 = space::XS;
/// Concentric with its tiles: their radius plus the padding around them.
const TRAY_RADIUS: f32 = style::RADII.s + TRAY_PAD;
/// The most of the board's pictures the tray offers.
const TRAY_BOARD_MAX: usize = 8;
/// The tallest a picture stands in a page. A portrait one, like a book cover,
/// narrows to keep its shape.
const PAGE_IMAGE_MAX_HEIGHT: f32 = 400.0;

/// A heading's type: each level a step down the scale from the page title.
/// Level 3 is the size of the body's small print, set apart by its weight.
fn heading(level: u8) -> (TextStyle, FontWeight) {
    match level {
        1 => (text::M, weight::HEAVY),
        2 => (text::S, weight::HEAVY),
        _ => (text::XS, weight::HEAVY),
    }
}

/// Room above a heading, on top of the gap between any two rows.
fn heading_space(level: u8) -> f32 {
    match level {
        1 => space::M,
        2 => space::S,
        _ => space::XS,
    }
}

/// Rows the "/" menu shows before it scrolls, headings aside.
const MENU_ROWS: f32 = 7.0;
/// One of the menu's rows: its padding around a line of text.
const MENU_ROW: f32 = 2.0 * space::XS + text::S.line;
/// MENU_ROWS rows, the gaps between them and the menu's padding.
const MENU_HEIGHT: f32 = MENU_ROWS * MENU_ROW + (MENU_ROWS - 1.0) * space::XXS + 2.0 * space::XXS;

/// Must run after gpui-component binds its inputs' keys: on the same chord
/// and at the same depth the later binding wins, and the inputs bind these two
/// to "select to the start/end".
pub fn bind_keys(cx: &mut App) {
    let inside = Some("Blocks > Input");
    cx.bind_keys([
        crate::keys::binding("secondary-shift-up", MoveBlockUp, inside, cx),
        crate::keys::binding("secondary-shift-down", MoveBlockDown, inside, cx),
    ]);
}

pub enum BlockEditorEvent {
    /// The user changed the content; `markdown` reads it.
    Changed,
    /// A key between the title and the body rewrote the title's text.
    TitleChanged,
    /// Pictures pasted, dropped or picked, to be stored and then placed under
    /// block `after` with `insert_images`.
    AddImages { after: BlockId, images: Vec<ImageSource> },
    /// A `[[Title]]` link was clicked; `title` is lowercased, and the link
    /// showed `label` at `bounds` in the window.
    OpenLink { title: String, label: SharedString, bounds: Bounds<Pixels> },
    /// The note's cover was picked (`Some`) or taken away (`None`).
    SetCover(Option<PathBuf>),
}

pub enum ImageSource {
    /// A picture's bytes and its format's extension ("png").
    Bytes { bytes: Vec<u8>, ext: String },
    File(PathBuf),
}

/// The block whose grip is being dragged.
#[derive(Clone, Copy)]
struct DraggedBlock(BlockId);

/// What follows the pointer during a drag. GPUI draws it at the window's
/// root, outside the zoomed canvas, so it restores the card's rem size itself.
struct DragPreview {
    text: SharedString,
    rem: Pixels,
    width: Pixels,
}

impl Render for DragPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = style::colors(cx);
        let card = div()
            .max_w(self.width)
            .min_w(len(space::L))
            .min_h(len(text::S.line))
            .px(len(space::XS))
            .rounded(len(style::RADII.s))
            .bg(c.popup)
            .shadow(style::shadow_m(&c))
            .opacity(DRAG_OPACITY)
            .font_family(cx.theme().font_family.clone())
            .text_style(text::S)
            .text_color(c.neutral_10)
            .truncate()
            .child(self.text.clone());
        zoomed(self.rem, div().pl(len(GUTTER)).child(card))
    }
}

struct BlockInput {
    state: Entity<TextareaState>,
    _subscription: Subscription,
}

/// What typed a menu open in a block.
#[derive(Clone, Copy, PartialEq)]
enum Trigger {
    /// A paragraph whose text starts with "/": the kinds of block.
    Slash,
    /// A `[[` at byte `start` with no `]]` yet: the notes to link.
    Link { start: usize },
}

#[derive(Clone, Copy, PartialEq)]
enum Popup {
    Closed,
    Open { block: BlockId, trigger: Trigger, highlighted: usize },
    /// Escaped: stays shut until the text stops being this trigger.
    Dismissed { block: BlockId, trigger: Trigger },
}

/// One row of the open menu.
#[derive(Clone)]
enum Choice {
    Slash(&'static SlashItem),
    Link(SharedString),
}

impl Choice {
    fn label(&self) -> SharedString {
        match self {
            Self::Slash(item) => item.label.into(),
            Self::Link(title) => title.clone(),
        }
    }

    fn hint(&self) -> &'static str {
        match self {
            Self::Slash(item) => item.hint,
            Self::Link(_) => "",
        }
    }

    fn icon(&self) -> &'static str {
        match self {
            Self::Slash(item) => item.icon,
            Self::Link(_) => style::ICON_FILE,
        }
    }

    /// The heading this row starts, when it is the first of its group.
    fn group(&self) -> Option<&'static str> {
        match self {
            Self::Slash(item) => Some(item.group),
            Self::Link(_) => None,
        }
    }
}

/// The open menu: its block, what opened it, the highlighted row and the rows on offer.
struct Menu {
    block: BlockId,
    trigger: Trigger,
    highlighted: usize,
    choices: Vec<Choice>,
}

pub struct BlockEditor {
    doc: Doc,
    inputs: HashMap<BlockId, BlockInput>,
    popup: Popup,
    /// The titles a `[[` link can name: the other nodes on the note's board.
    link_targets: Vec<String>,
    /// The link that was clicked, hidden while its text travels to the linked note.
    departed: Option<(BlockId, std::ops::Range<usize>)>,
    /// Hidden while a link's text arrives to take its place.
    title_hidden: bool,
    scroll: ScrollHandle,
    /// The "/" menu's own scrolling, to keep its highlighted row in view.
    menu_scroll: ScrollHandle,
    /// A note's title, drawn as the first row. Whoever made it owns its text.
    title: Option<Entity<InputState>>,
    /// Where the block being dragged would land.
    drop: Option<Place>,
    /// The note's cover, shown above the title.
    cover: Option<PathBuf>,
    /// Pixel sizes of the body's pictures, read once from their files.
    picture_sizes: RefCell<HashMap<String, Option<(f32, f32)>>>,
    /// The pictures on the note's board, newest first: what the cover tray offers first.
    board_pictures: Vec<PathBuf>,
    /// The cover tray, while it is open.
    tray: Option<CoverTray>,
}

/// "Add cover" or "Change" opened it: the strip opens at the top of the page
/// and the tray under it offers pictures to try there before one is picked.
struct CoverTray {
    /// The board's pictures, then the theme's colors.
    choices: Vec<PathBuf>,
    /// How many of `choices`, from the start, are the board's.
    board: usize,
    /// The choice shown in the strip: pointed at, or walked to with the arrows.
    highlighted: Option<usize>,
}

impl CoverTray {
    /// Each section starts a row of its own: the row and column of choice `ix`.
    fn cell(&self, ix: usize) -> (usize, usize) {
        let board_rows = self.board.div_ceil(TRAY_COLUMNS);
        if ix < self.board {
            (ix / TRAY_COLUMNS, ix % TRAY_COLUMNS)
        } else {
            let ix = ix - self.board;
            (board_rows + ix / TRAY_COLUMNS, ix % TRAY_COLUMNS)
        }
    }

    /// The choice at `row`, at `column` or the last one before it in a short row.
    fn at(&self, row: usize, column: usize) -> Option<usize> {
        let in_row: Vec<usize> = (0..self.choices.len()).filter(|&ix| self.cell(ix).0 == row).collect();
        in_row.get(column.min(in_row.len().checked_sub(1)?)).copied()
    }

    /// The arrows walk the grid; the first press lights the first choice.
    fn walk(&mut self, dx: isize, dy: isize) {
        if self.choices.is_empty() {
            return;
        }
        let Some(ix) = self.highlighted else {
            self.highlighted = Some(0);
            return;
        };
        if dy == 0 {
            let last = self.choices.len() as isize - 1;
            self.highlighted = Some((ix as isize + dx).clamp(0, last) as usize);
            return;
        }
        let (row, column) = self.cell(ix);
        let Some(row) = row.checked_add_signed(dy) else { return };
        if let Some(to) = self.at(row, column) {
            self.highlighted = Some(to);
        }
    }
}

impl EventEmitter<BlockEditorEvent> for BlockEditor {}

impl BlockEditor {
    pub fn new(
        markdown: &str,
        title: Option<Entity<InputState>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = Self {
            doc: Doc::parse(markdown),
            inputs: HashMap::new(),
            popup: Popup::Closed,
            link_targets: Vec::new(),
            departed: None,
            title_hidden: false,
            scroll: ScrollHandle::new(),
            menu_scroll: ScrollHandle::new(),
            title,
            drop: None,
            picture_sizes: RefCell::default(),
            cover: None,
            board_pictures: Vec::new(),
            tray: None,
        };
        this.reconcile(None, window, cx);
        this
    }

    pub fn markdown(&self) -> String {
        self.doc.to_markdown()
    }

    /// Replaces the content, keeping the keyboard here if it was.
    pub fn set_markdown(&mut self, markdown: &str, window: &mut Window, cx: &mut Context<Self>) {
        let focused = self.focused(window, cx).and_then(|id| self.doc.index(id));
        self.doc = Doc::parse(markdown);
        // Ids restart with the new doc, so no input can be carried over.
        self.inputs.clear();
        self.popup = Popup::Closed;
        let caret = focused.map(|ix| {
            let block = &self.doc.blocks[ix.min(self.doc.blocks.len() - 1)];
            Caret::at(block.id, block.text.len())
        });
        self.reconcile(caret, window, cx);
    }

    /// Shows `cover` above the title, or none.
    pub fn set_cover(&mut self, cover: Option<&Path>, cx: &mut Context<Self>) {
        if self.cover.as_deref() == cover {
            return;
        }
        self.cover = cover.map(Path::to_path_buf);
        cx.notify();
    }

    /// "Add cover" or "Change": the picked picture becomes the note's cover.
    fn prompt_for_cover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Use as cover".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else { return };
            let Some(ImageSource::File(path)) = pictures(&paths).into_iter().next() else { return };
            this.update(cx, |this, cx| {
                if this.tray.is_some() {
                    this.close_tray(Some(path), cx);
                } else {
                    cx.emit(BlockEditorEvent::SetCover(Some(path)));
                }
            })
            .ok();
        })
        .detach();
    }

    /// A small button over the page's head: an icon and a word.
    fn cover_button(
        &self,
        id: &'static str,
        icon: &'static str,
        label: &'static str,
        c: &Colors,
        cx: &mut Context<Self>,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> gpui::Stateful<Div> {
        div()
            .id(id)
            .flex()
            .items_center()
            .flex_none()
            .gap(len(space::XXS))
            .px(len(PILL_PAD))
            .h(len(PILL_H))
            .rounded_full()
            .text_style(text::XS)
            .text_color(c.neutral_8)
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .on_click(cx.listener(move |this, _, window, cx| on_click(this, window, cx)))
            .child(svg().path(icon).size(len(text::XS.size)).text_color(c.neutral_7))
            .child(label)
    }

    /// The top of a page: the cover edge to edge, or "Add cover" on a row of
    /// its own above the title. That way in is always there, quiet until the
    /// head is pointed at, so it can be found. While the tray is open the strip
    /// shows what is pointed at, the cover so far, or room for one.
    fn page_head(&self, title: Div, c: &Colors, cx: &mut Context<Self>) -> Div {
        let head = div().flex_none().relative().flex().flex_col().group("page-head");
        // The scroll's bounds are last frame's: its width is the sheet's.
        let width = f32::from(self.scroll.bounds().size.width);
        if let Some(tray) = &self.tray {
            let shown = tray.highlighted.map(|ix| tray.choices[ix].clone()).or_else(|| self.cover.clone());
            let empty = shown.is_none();
            let strip = (width > 0.0).then(|| {
                self.cover_strip(shown, width, c).when(empty, |el| {
                    el.flex().items_center().justify_center().text_style(text::XS).text_color(c.neutral_7).child("Pick a cover")
                })
            });
            return head.children(strip).child(self.tray_view(tray, width, c, cx)).child(title);
        }
        let Some(path) = self.cover.clone() else {
            let add = self
                .cover_button("cover-add", style::ICON_IMAGE, "Add cover", c, cx, |this, _, cx| this.open_tray(cx))
                .hover(|el| el.bg(c.neutral_3))
                .debug_selector(|| "cover-add".into());
            let row = div()
                .flex_none()
                .flex()
                .h(len(PILL_H))
                .mt(len(COVER_ADD_INSET - PAGE_PAD))
                .ml(len(COVER_ADD_INSET - (PAGE_PAD - GUTTER)))
                .mb(len(space::XS))
                .opacity(COVER_ADD_REST)
                .group_hover("page-head", |el| el.opacity(1.))
                .child(add);
            return head.child(row).child(title);
        };
        if width <= 0.0 {
            return head.child(title);
        }
        // One floating bar in the page's top-right corner, its buttons plain on it.
        let plain = |el: gpui::Stateful<Div>| el.hover(|el| el.bg(c.neutral_3));
        let controls = div()
            .absolute()
            .top(len(COVER_BAR_INSET))
            .right(len(COVER_BAR_INSET))
            .flex()
            .gap(len(space::XXS))
            .p(len(COVER_BAR_PAD))
            .rounded_full()
            .bg(c.popup)
            .shadow(style::shadow_m(c))
            .opacity(0.)
            .group_hover("page-cover", |el| el.opacity(1.))
            .child(plain(self.cover_button("cover-change", style::ICON_PENCIL_SIMPLE, "Change", c, cx, |this, _, cx| {
                this.open_tray(cx)
            }))
            .debug_selector(|| "cover-change".into()))
            .child(plain(self.cover_button("cover-remove", style::ICON_TRASH, "Remove", c, cx, |_, _, cx| {
                cx.emit(BlockEditorEvent::SetCover(None))
            })));
        let strip = self.cover_strip(Some(path), width, c).group("page-cover").child(controls);
        head.child(strip).child(title)
    }

    /// The strip at the top of the page, edge to edge and of COVER_ASPECT,
    /// showing `picture` cropped about its center, never boxed in grey bars.
    /// While the tray is open it already has that shape, so trying a picture
    /// shows the crop it will keep and the tray under it never jumps.
    fn cover_strip(&self, picture: Option<PathBuf>, width: f32, c: &Colors) -> Div {
        div()
            .relative()
            .flex_none()
            .mt(len(-PAGE_PAD))
            .ml(len(-(PAGE_PAD - GUTTER)))
            .mb(len(space::M))
            .w(px(width))
            .h(px(width / COVER_ASPECT))
            // GPUI clips to rectangles: the strip carries the page's top corners itself.
            .rounded_t(len(PAGE_RADIUS))
            .bg(c.neutral_3)
            .debug_selector(|| "cover-strip".into())
            .children(picture.map(|path| {
                img(path).absolute().top_0().left_0().size_full().rounded_t(len(PAGE_RADIUS)).object_fit(ObjectFit::Cover)
            }))
    }

    /// The tray under the open strip: the board's pictures, the theme's colors,
    /// and a way to bring one from disk. Its tiles line up with the title.
    fn tray_view(&self, tray: &CoverTray, width: f32, c: &Colors, cx: &mut Context<Self>) -> Div {
        let tile = |ix: usize, path: &PathBuf, cx: &mut Context<Self>| {
            let lit = tray.highlighted == Some(ix);
            let path = path.clone();
            let shadows = if lit {
                // A gap in the tray's own color, then the accent.
                let ring = |color, spread: f32| gpui::BoxShadow {
                    color,
                    offset: point(px(0.), px(0.)),
                    blur_radius: px(0.),
                    spread_radius: px(spread),
                    inset: false,
                };
                vec![ring(c.color_1, 4.0), ring(c.popup, 2.0)]
            } else {
                vec![style::ring_hairline(c)]
            };
            div()
                .id(("cover-tile", ix))
                .debug_selector(move || format!("cover-tile {ix}"))
                .flex_none()
                .w(len(TILE_W))
                .h(len(TILE_H))
                .rounded(len(style::RADII.s))
                .bg(c.neutral_3)
                .shadow(shadows)
                .cursor_pointer()
                .relative()
                .overflow_hidden()
                // Out of the flow, so the picture takes the tile's size and never its own.
                .child(img(path.clone()).absolute().top_0().left_0().size_full().rounded(len(style::RADII.s)).object_fit(ObjectFit::Cover))
                .on_mouse_move(cx.listener(move |this, _, _, cx| {
                    if let Some(tray) = &mut this.tray
                        && tray.highlighted != Some(ix)
                    {
                        tray.highlighted = Some(ix);
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(move |this, _, _, cx| this.close_tray(Some(path.clone()), cx)))
        };
        let heading = |label: &'static str| {
            div().pb(len(space::XXS)).text_style(text::XS).font_weight(weight::MEDIUM).text_color(c.neutral_7).child(label)
        };
        let grid = |tiles: Vec<gpui::Stateful<Div>>| {
            div()
                .flex()
                .flex_wrap()
                .gap(len(space::XXS))
                .w(len(TRAY_COLUMNS as f32 * TILE_W + (TRAY_COLUMNS - 1) as f32 * space::XXS))
                .children(tiles)
        };
        let (board, colors) = tray.choices.split_at(tray.board);
        let board: Vec<_> = board.iter().enumerate().map(|(ix, path)| tile(ix, path, cx)).collect();
        let colors: Vec<_> = colors.iter().enumerate().map(|(ix, path)| tile(tray.board + ix, path, cx)).collect();
        let upload = self
            .cover_button("cover-upload", style::ICON_PLUS, "Upload…", c, cx, |this, window, cx| this.prompt_for_cover(window, cx))
            .hover(|el| el.bg(c.neutral_3));
        let foot = div()
            .mt(len(space::XS))
            .pt(len(space::XS))
            .border_t_1()
            .border_color(c.neutral_10.opacity(style::HAIRLINE))
            .flex()
            .items_center()
            .gap(len(space::XS))
            .child(upload)
            .child(div().text_style(text::XS).text_color(c.neutral_7).child("or paste or drop one"));
        let surface = div()
            .id("cover-tray")
            .debug_selector(|| "cover-tray".into())
            .occlude()
            .flex()
            .flex_col()
            .p(len(TRAY_PAD))
            .rounded(len(TRAY_RADIUS))
            .bg(c.popup)
            .shadow({
                let mut shadows = style::shadow_m(c);
                shadows.insert(0, style::ring_hairline(c));
                shadows
            })
            // A press on the tray must not reach the canvas or take the keyboard from the page.
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .on_mouse_down_out(cx.listener(|this, _, _, cx| this.close_tray(None, cx)))
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if let Some(tray) = &mut this.tray
                    && !*hovered
                {
                    tray.highlighted = None;
                    cx.notify();
                }
            }))
            .when(!board.is_empty(), |el| el.child(heading("From this board")).child(grid(board).mb(len(space::S))))
            .child(heading("Colors"))
            .child(grid(colors))
            .child(foot);
        // Under the strip, its tiles' left edge on the title's text.
        div()
            .absolute()
            .top(px(width / COVER_ASPECT - PAGE_PAD + space::XS))
            .left(len(GUTTER + TITLE_INSET - TRAY_PAD))
            .child(deferred(anchored().child(surface)).with_priority(1))
    }

    /// Opens the tray, with the cover so far lit when it is one on offer.
    fn open_tray(&mut self, cx: &mut Context<Self>) {
        let c = style::colors(cx);
        let mut choices: Vec<PathBuf> = self.board_pictures.iter().take(TRAY_BOARD_MAX).cloned().collect();
        let board = choices.len();
        choices.extend(crate::cover_colors::covers(&c));
        self.tray = Some(CoverTray { choices, board, highlighted: None });
        cx.notify();
    }

    /// Closes the tray. `pick` becomes the cover; with none the cover stays as it was.
    fn close_tray(&mut self, pick: Option<PathBuf>, cx: &mut Context<Self>) {
        if self.tray.take().is_none() {
            return;
        }
        if let Some(path) = pick {
            cx.emit(BlockEditorEvent::SetCover(Some(path)));
        }
        cx.notify();
    }

    pub fn set_board_pictures(&mut self, pictures: Vec<PathBuf>) {
        self.board_pictures = pictures;
    }

    pub fn set_link_targets(&mut self, titles: Vec<String>) {
        self.link_targets = titles;
    }

    pub fn set_title_hidden(&mut self, hidden: bool, cx: &mut Context<Self>) {
        self.title_hidden = hidden;
        cx.notify();
    }

    /// Puts the keyboard in the first block.
    pub fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let first = self.first_text().id;
        self.inputs[&first].state.update(cx, |state, cx| state.focus(window, cx));
    }

    /// The doc always ends in one.
    fn first_text(&self) -> &Block {
        self.doc.blocks.iter().find(|b| b.kind.is_text()).expect("a doc ends in a text block")
    }

    /// The nearest block below (`down`) or above `ix` that takes the keyboard.
    fn text_beside(&self, ix: usize, down: bool) -> Option<usize> {
        let is_text = |at: &usize| self.doc.blocks[*at].kind.is_text();
        if down { (ix + 1..self.doc.blocks.len()).find(is_text) } else { (0..ix).rev().find(is_text) }
    }

    /// Places stored pictures, by absolute path, under block `after`.
    pub fn insert_images(&mut self, after: BlockId, paths: &[String], window: &mut Window, cx: &mut Context<Self>) {
        let Some(caret) = self.doc.insert_images(after, paths) else { return };
        self.reconcile(Some(caret), window, cx);
        cx.emit(BlockEditorEvent::Changed);
    }

    fn remove_image(&mut self, id: BlockId, cx: &mut Context<Self>) {
        self.doc.remove(id);
        cx.emit(BlockEditorEvent::Changed);
        cx.notify();
    }

    /// Where pasted pictures go: under the block being typed in, or at the
    /// top from the title.
    fn anchor(&self, window: &Window, cx: &App) -> Option<BlockId> {
        self.focused(window, cx).or_else(|| self.focused_title(window, cx).map(|_| self.doc.blocks[0].id))
    }

    /// Cmd+V with a picture, or picture files, on the clipboard. Anything
    /// else is the input's to paste.
    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        let Some(after) = self.anchor(window, cx) else { return };
        let Some(item) = cx.read_from_clipboard() else { return };
        let images: Vec<ImageSource> = item
            .entries()
            .iter()
            .flat_map(|entry| match entry {
                ClipboardEntry::Image(image) => vec![ImageSource::Bytes {
                    bytes: image.bytes.clone(),
                    ext: image.format.extension().to_owned(),
                }],
                ClipboardEntry::ExternalPaths(paths) => pictures(paths.paths()),
                _ => vec![],
            })
            .collect();
        if images.is_empty() {
            return;
        }
        cx.stop_propagation();
        // With the tray open, a pasted picture is the cover.
        if self.tray.is_some() {
            return self.close_tray(images.into_iter().next().and_then(picture_file), cx);
        }
        cx.emit(BlockEditorEvent::AddImages { after, images });
    }

    /// Picture files dropped on the page land under the row they fell on.
    /// Other files are ignored rather than becoming nodes behind the page.
    fn files_dropped(&mut self, files: &ExternalPaths, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        let images = pictures(files.paths());
        if images.is_empty() {
            return;
        }
        // With the tray open, a dropped picture is the cover.
        if self.tray.is_some() {
            return self.close_tray(images.into_iter().next().and_then(picture_file), cx);
        }
        let at = window.mouse_position();
        let rows = self.doc.blocks.iter().enumerate();
        let mut after = self.doc.blocks.last().expect("a doc is never empty").id;
        for (ix, block) in rows {
            if self.scroll.bounds_for_item(self.item(ix)).is_some_and(|row| at.y < row.bottom()) {
                after = block.id;
                break;
            }
        }
        cx.emit(BlockEditorEvent::AddImages { after, images });
    }

    /// "/Image": the files the user picks replace the command's line.
    fn prompt_for_images(&mut self, after: BlockId, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Add".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else { return };
            this.update(cx, |_, cx| {
                let images = pictures(&paths);
                if !images.is_empty() {
                    cx.emit(BlockEditorEvent::AddImages { after, images });
                }
            })
            .ok();
        })
        .detach();
    }

    fn focused(&self, window: &Window, cx: &App) -> Option<BlockId> {
        self.inputs
            .iter()
            .find(|(_, input)| input.state.read(cx).focus_handle(cx).is_focused(window))
            .map(|(id, _)| *id)
    }

    fn focused_title(&self, window: &Window, cx: &App) -> Option<Entity<InputState>> {
        self.title.clone().filter(|title| title.read(cx).focus_handle(cx).is_focused(window))
    }

    /// The scroll container's child that draws block `ix`: the title row comes first.
    fn item(&self, ix: usize) -> usize {
        ix + usize::from(self.title.is_some())
    }

    fn caret(&self, window: &Window, cx: &App) -> Option<Caret> {
        let block = self.focused(window, cx)?;
        Some(Caret { block, range: self.inputs[&block].state.read(cx).selected_range() })
    }

    /// Brings the inputs in line with the doc, then moves the keyboard to `caret`.
    fn reconcile(&mut self, caret: Option<Caret>, window: &mut Window, cx: &mut Context<Self>) {
        let Self { doc, inputs, .. } = self;
        inputs.retain(|id, _| doc.index(*id).is_some());
        for block in doc.blocks.iter().filter(|b| b.kind.is_text()) {
            if let Some(input) = inputs.get(&block.id) {
                if input.state.read(cx).value() != block.text {
                    input.state.update(cx, |state, cx| state.set_value(block.text.clone(), window, cx));
                    link_tokens(&input.state, cx);
                }
                continue;
            }
            let state = cx.new(|cx| {
                TextareaState::new(window, cx)
                    .auto_grow(1, usize::MAX)
                    .soft_wrap(true)
                    .default_value(block.text.clone())
            });
            let id = block.id;
            let _subscription =
                cx.subscribe_in(&state, window, move |this, _, event: &InputEvent, window, cx| {
                    match event {
                        InputEvent::Change => this.text_changed(id, window, cx),
                        InputEvent::Focus | InputEvent::Blur => this.show_placeholder(window, cx),
                        InputEvent::PressEnter { .. } => {}
                    }
                });
            link_tokens(&state, cx);
            inputs.insert(id, BlockInput { state, _subscription });
        }
        if let Some(caret) = caret {
            self.place(caret, window, cx);
        }
        self.show_placeholder(window, cx);
        cx.notify();
    }

    fn place(&mut self, caret: Caret, window: &mut Window, cx: &mut Context<Self>) {
        let Some(input) = self.inputs.get(&caret.block) else { return };
        input.state.update(cx, |state, cx| {
            state.set_selections(vec![(caret.range, false)], cx);
            state.focus(window, cx);
        });
        if let Some(ix) = self.doc.index(caret.block) {
            self.scroll.scroll_to_item(self.item(ix));
        }
    }

    fn place_in_title(&self, title: &Entity<InputState>, at: usize, window: &mut Window, cx: &mut App) {
        title.update(cx, |state, cx| {
            state.set_selections(vec![(at..at, false)], cx);
            state.focus(window, cx);
        });
        self.scroll.scroll_to_item(0);
    }

    /// Only the block being typed in invites a command; the rest stay bare.
    fn show_placeholder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focused = self.focused(window, cx);
        for (id, input) in &self.inputs {
            let invite = focused == Some(*id) && self.doc.block(*id).is_some_and(|b| b.kind == Kind::Paragraph);
            let text = if invite { PLACEHOLDER } else { "" };
            input.state.update(cx, |state, cx| state.set_placeholder(text, window, cx));
        }
    }

    fn text_changed(&mut self, id: BlockId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(input) = self.inputs.get(&id) else { return };
        let (text, range) = {
            let state = input.state.read(cx);
            (state.value(), state.selected_range())
        };
        self.doc.set_text(id, &text);
        link_tokens(&input.state.clone(), cx);
        if let Some(caret) = self.doc.apply(Caret { block: id, range }, Command::TextChanged) {
            self.reconcile(Some(caret), window, cx);
        }
        let caret = self.caret(window, cx).filter(|c| c.block == id).map_or(0, |c| c.range.end);
        let trigger = self.doc.block(id).and_then(|block| match &block.kind {
            Kind::Paragraph if block.text.starts_with('/') => Some(Trigger::Slash),
            Kind::Code { .. } | Kind::Raw | Kind::Image { .. } => None,
            _ => link_start(&block.text, caret).map(|start| Trigger::Link { start }),
        });
        self.popup = match (trigger, self.popup) {
            (None, _) => Popup::Closed,
            (Some(t), Popup::Dismissed { block, trigger }) if block == id && trigger == t => self.popup,
            (Some(trigger), _) => Popup::Open { block: id, trigger, highlighted: 0 },
        };
        self.menu_scroll.scroll_to_item(0);
        // Follows a block that grows past the bottom of the card. One taller
        // than the card would be scrolled to its top on every key instead.
        if let Some(ix) = self.doc.index(id)
            && let Some(row) = self.scroll.bounds_for_item(self.item(ix))
            && row.size.height < self.scroll.bounds().size.height
        {
            self.scroll.scroll_to_item(self.item(ix));
        }
        cx.emit(BlockEditorEvent::Changed);
        cx.notify();
    }

    /// Runs an editing rule at the caret. `false` leaves the key to the input.
    fn run(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(caret) = self.caret(window, cx) else { return false };
        let Some(caret) = self.doc.apply(caret, command) else { return false };
        self.reconcile(Some(caret), window, cx);
        cx.emit(BlockEditorEvent::Changed);
        true
    }

    fn command(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        if self.run(command, window, cx) {
            cx.stop_propagation();
        }
    }

    fn menu(&self, window: &Window, cx: &App) -> Option<Menu> {
        let Popup::Open { block, trigger, highlighted } = self.popup else { return None };
        if self.focused(window, cx) != Some(block) {
            return None;
        }
        let text = &self.doc.block(block)?.text;
        let choices: Vec<Choice> = match trigger {
            Trigger::Slash => slash_matches(text.strip_prefix('/')?).into_iter().map(Choice::Slash).collect(),
            Trigger::Link { start } => {
                let caret = self.caret(window, cx)?.range.end;
                let typed = text.get(start + 2..caret)?;
                link_matches(&self.link_targets, typed).into_iter().map(|t| Choice::Link(t.to_owned().into())).collect()
            }
        };
        let last = choices.len().checked_sub(1)?;
        Some(Menu { block, trigger, highlighted: highlighted.min(last), choices })
    }

    fn pick(&mut self, block: BlockId, trigger: Trigger, choice: Choice, window: &mut Window, cx: &mut Context<Self>) {
        self.popup = Popup::Closed;
        match (trigger, choice) {
            (_, Choice::Slash(SlashItem { turn: Turn::Link, .. })) => {
                self.doc.set_text(block, "[[");
                self.popup = Popup::Open { block, trigger: Trigger::Link { start: 0 }, highlighted: 0 };
                self.reconcile(Some(Caret::at(block, 2)), window, cx);
            }
            (_, Choice::Slash(SlashItem { turn: Turn::Into(kind), .. })) => {
                self.doc.set_text(block, "");
                let kind = kind();
                let image = !kind.is_text();
                if !image {
                    self.doc.set_kind(block, kind);
                }
                self.reconcile(Some(Caret::at(block, 0)), window, cx);
                if image {
                    self.prompt_for_images(block, window, cx);
                }
            }
            (Trigger::Link { start }, Choice::Link(title)) => {
                let Some(text) = self.doc.block(block).map(|b| b.text.clone()) else { return };
                let caret = self.caret(window, cx).map_or(text.len(), |c| c.range.end);
                let rest = &text[caret..];
                let rest = rest.strip_prefix("]]").unwrap_or(rest);
                let link = format!("[[{title}]]");
                self.doc.set_text(block, &format!("{}{link}{rest}", &text[..start]));
                self.reconcile(Some(Caret::at(block, start + link.len())), window, cx);
            }
            (Trigger::Slash, Choice::Link(_)) => return,
        }
        cx.emit(BlockEditorEvent::Changed);
        cx.notify();
    }

    fn enter(&mut self, action: &Enter, window: &mut Window, cx: &mut Context<Self>) {
        if action.secondary {
            return;
        }
        if let Some(tray) = &self.tray {
            let pick = tray.highlighted.map(|ix| tray.choices[ix].clone());
            self.close_tray(pick, cx);
            return cx.stop_propagation();
        }
        if let Some(title) = self.focused_title(window, cx) {
            self.split_title(&title, window, cx);
            return cx.stop_propagation();
        }
        if let Some(menu) = self.menu(window, cx) {
            let choice = menu.choices[menu.highlighted].clone();
            self.pick(menu.block, menu.trigger, choice, window, cx);
            return cx.stop_propagation();
        }
        self.command(if action.shift { Command::ShiftEnter } else { Command::Enter }, window, cx);
    }

    /// Enter in the title: what follows the caret becomes the first block.
    fn split_title(&mut self, title: &Entity<InputState>, window: &mut Window, cx: &mut Context<Self>) {
        let (text, range) = {
            let state = title.read(cx);
            (state.value(), state.selected_range())
        };
        let tail = text[range.end..].to_owned();
        if range.start < text.len() {
            let head = text[..range.start].to_owned();
            title.update(cx, |state, cx| state.set_value(head, window, cx));
            cx.emit(BlockEditorEvent::TitleChanged);
        }
        let carried = !tail.is_empty();
        let caret = self.doc.open_first(tail);
        self.reconcile(Some(caret), window, cx);
        if carried {
            cx.emit(BlockEditorEvent::Changed);
        }
    }

    /// Backspace at the very start of the body joins its first paragraph to the title.
    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        let first = self.doc.blocks[0].id;
        let joins = self.caret(window, cx) == Some(Caret::at(first, 0));
        if let Some(title) = self.title.clone().filter(|_| joins)
            && let Some(text) = self.doc.take_first()
        {
            let head = title.read(cx).value();
            // The title is one line; a paragraph may hold several.
            let joined = format!("{head}{}", text.replace('\n', " "));
            title.update(cx, |state, cx| state.set_value(joined, window, cx));
            self.place_in_title(&title, head.len(), window, cx);
            self.reconcile(None, window, cx);
            if !text.is_empty() {
                cx.emit(BlockEditorEvent::TitleChanged);
                cx.emit(BlockEditorEvent::Changed);
            }
            return cx.stop_propagation();
        }
        self.command(Command::Backspace, window, cx);
    }

    fn escape(&mut self, _: &Escape, window: &mut Window, cx: &mut Context<Self>) {
        if self.tray.is_some() {
            self.close_tray(None, cx);
            return cx.stop_propagation();
        }
        if let Some(Menu { block, trigger, .. }) = self.menu(window, cx) {
            self.popup = Popup::Dismissed { block, trigger };
            cx.notify();
            cx.stop_propagation();
        }
    }

    /// Up and Down drive the menu while it is open; otherwise they cross to
    /// the neighboring block from the first or last visual row, keeping the column.
    fn vertical(&mut self, down: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tray) = &mut self.tray {
            tray.walk(0, if down { 1 } else { -1 });
            cx.notify();
            return cx.stop_propagation();
        }
        if let Some(Menu { block, trigger, highlighted, choices }) = self.menu(window, cx) {
            let highlighted = if down {
                (highlighted + 1).min(choices.len() - 1)
            } else {
                highlighted.saturating_sub(1)
            };
            self.popup = Popup::Open { block, trigger, highlighted };
            self.menu_scroll.scroll_to_item(highlighted);
            cx.notify();
            return cx.stop_propagation();
        }
        if let Some(title) = self.focused_title(window, cx) {
            if down {
                let column = title.read(cx).selected_range().end;
                let caret = self.landing(self.first_text(), true, column, cx);
                self.place(caret, window, cx);
                cx.stop_propagation();
            }
            return;
        }
        let Some(caret) = self.caret(window, cx).filter(|caret| caret.range.is_empty()) else { return };
        let Some(ix) = self.doc.index(caret.block) else { return };
        let (row, column, rows) = {
            let state = self.inputs[&caret.block].state.read(cx);
            let map = state.display_map();
            let row = map.offset_to_display_row(caret.range.start, false);
            let column = caret.range.start.saturating_sub(map.display_row_column_to_offset(row, 0));
            (row, column, map.display_row_count())
        };
        if !down && row == 0 && self.text_beside(ix, false).is_none() {
            return self.leave_for_title(window, cx);
        }
        let leaves = if down { row + 1 >= rows } else { row == 0 };
        let target = leaves.then(|| self.text_beside(ix, down)).flatten();
        let Some(block) = target.map(|ix| &self.doc.blocks[ix]) else { return };
        let caret = self.landing(block, down, column, cx);
        self.place(caret, window, cx);
        cx.stop_propagation();
    }

    /// Where a caret arriving in `block` from the row above (`down`) or below
    /// lands when it keeps its column.
    fn landing(&self, block: &Block, down: bool, column: usize, cx: &App) -> Caret {
        let map = self.inputs[&block.id].state.read(cx).display_map();
        let row = if down { 0 } else { map.display_row_count().saturating_sub(1) };
        let offset = map.display_row_column_to_offset(row, column).min(block.text.len());
        let offset = (0..=offset).rev().find(|at| block.text.is_char_boundary(*at)).unwrap_or(0);
        Caret::at(block.id, offset)
    }

    /// Up or Left out of the top of the body goes to the end of the title, when there is one.
    fn leave_for_title(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(title) = &self.title else { return };
        let end = title.read(cx).value().len();
        self.place_in_title(title, end, window, cx);
        cx.stop_propagation();
    }

    /// Left at the start of a block and Right at its end cross to the neighbor.
    fn horizontal(&mut self, right: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tray) = &mut self.tray {
            tray.walk(if right { 1 } else { -1 }, 0);
            cx.notify();
            return cx.stop_propagation();
        }
        if let Some(title) = self.focused_title(window, cx) {
            let state = title.read(cx);
            if right && state.selected_range() == (state.value().len()..state.value().len()) {
                self.place(Caret::at(self.first_text().id, 0), window, cx);
                cx.stop_propagation();
            }
            return;
        }
        let Some(caret) = self.caret(window, cx).filter(|caret| caret.range.is_empty()) else { return };
        let Some(ix) = self.doc.index(caret.block) else { return };
        let at = caret.range.start;
        if !right && at == 0 && self.text_beside(ix, false).is_none() {
            return self.leave_for_title(window, cx);
        }
        let edge = if right { at == self.doc.blocks[ix].text.len() } else { at == 0 };
        let target = edge.then(|| self.text_beside(ix, right)).flatten();
        let Some(block) = target.map(|ix| &self.doc.blocks[ix]) else { return };
        let caret = Caret::at(block.id, if right { 0 } else { block.text.len() });
        self.place(caret, window, cx);
        cx.stop_propagation();
    }

    fn toggle_task(&mut self, id: BlockId, cx: &mut Context<Self>) {
        self.doc.toggle_task(id);
        cx.emit(BlockEditorEvent::Changed);
        cx.notify();
    }

    /// Cmd+Shift+Up/Down. In the title the chord stays the input's.
    fn shift(&mut self, down: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.focused(window, cx) else { return };
        cx.stop_propagation();
        let moved = if down { self.doc.move_down(id) } else { self.doc.move_up(id) };
        if moved {
            self.moved(id, window, cx);
        }
    }

    /// After `id` changed place: the keyboard is in it and it is in view.
    fn moved(&mut self, id: BlockId, window: &mut Window, cx: &mut Context<Self>) {
        let caret = (self.focused(window, cx) != Some(id))
            .then(|| self.doc.block(id).map(|block| Caret::at(id, block.text.len())))
            .flatten();
        self.reconcile(caret, window, cx);
        if let Some(ix) = self.doc.index(id) {
            self.scroll.scroll_to_item(self.item(ix));
        }
        cx.emit(BlockEditorEvent::Changed);
    }

    fn drag_moved(&mut self, event: &DragMoveEvent<DraggedBlock>, cx: &mut Context<Self>) {
        let place = self.place_at(event.drag(cx).0, event.event.position);
        if place != self.drop {
            self.drop = place;
            cx.notify();
        }
    }

    /// Where block `id` would land if dropped `at`: above or below the row
    /// there, by the half of it the pointer is in. The gap under a row is the
    /// top of the next one. `None` outside the editor and where the drop would
    /// move nothing.
    fn place_at(&self, id: BlockId, at: Point<Pixels>) -> Option<Place> {
        if !self.scroll.bounds().contains(&at) {
            return None;
        }
        let mut place = None;
        for (ix, block) in self.doc.blocks.iter().enumerate() {
            let row = self.scroll.bounds_for_item(self.item(ix))?;
            place = Some(if at.y < row.center().y { Place::Before(block.id) } else { Place::After(block.id) });
            if at.y < row.bottom() {
                break;
            }
        }
        place.filter(|place| self.doc.accepts(id, *place))
    }

    fn dropped(&mut self, drag: &DraggedBlock, window: &mut Window, cx: &mut Context<Self>) {
        self.drop = None;
        // Asked again here: a quick drag can end before any move reported it.
        if let Some(place) = self.place_at(drag.0, window.mouse_position())
            && self.doc.move_block(drag.0, place)
        {
            self.moved(drag.0, window, cx);
        }
        cx.notify();
    }

    /// The window rectangle of block `ix`'s row, grip gutter included.
    #[cfg(test)]
    pub fn row_bounds(&self, ix: usize) -> gpui::Bounds<Pixels> {
        self.scroll.bounds_for_item(self.item(ix)).expect("the row was drawn")
    }

    /// The window rectangle of a bare page's title row: the page's head, less
    /// the row "Add cover" sits on above it.
    #[cfg(test)]
    pub fn title_bounds(&self) -> gpui::Bounds<Pixels> {
        assert!(self.cover.is_none() && self.tray.is_none(), "a bare page");
        let head = self.scroll.bounds_for_item(0).expect("the title was drawn");
        let above = px(TITLE_TOP_BARE - PAGE_PAD);
        gpui::Bounds::new(head.origin + point(px(0.), above), gpui::size(head.size.width, head.size.height - above))
    }

    #[cfg(test)]
    pub fn link_tokens(&self, cx: &App) -> Vec<(String, String)> {
        self.inputs
            .values()
            .flat_map(|input| input.state.read(cx).tokens().to_vec())
            .map(|span| (span.token().id().to_string(), span.token().label().to_string()))
            .collect()
    }

    #[cfg(test)]
    pub fn title_hidden(&self) -> bool {
        self.title_hidden
    }

    #[cfg(test)]
    pub fn menu_labels(&self, window: &Window, cx: &App) -> Vec<String> {
        self.menu(window, cx).map_or(Vec::new(), |m| m.choices.iter().map(|c| c.label().to_string()).collect())
    }

    /// The window rectangle of the open "/" menu.
    #[cfg(test)]
    pub fn menu_bounds(&self) -> gpui::Bounds<Pixels> {
        self.menu_scroll.bounds()
    }

    /// The page's scroll: its bounds are the sheet's.
    #[cfg(test)]
    pub fn page_bounds(&self) -> gpui::Bounds<Pixels> {
        self.scroll.bounds()
    }

    /// The cover tray's lit choice, while it is open.
    #[cfg(test)]
    pub fn tray_highlighted(&self) -> Option<usize> {
        self.tray.as_ref().and_then(|tray| tray.highlighted)
    }

    /// Six dots in the row's gutter, shown while the row is hovered. Dragging
    /// them moves the block.
    fn grip(
        &self,
        block: &Block,
        group: SharedString,
        c: &Colors,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let id = block.id;
        let text = match &block.kind {
            Kind::Image { alt } if alt.is_empty() => "Image".to_owned(),
            Kind::Image { alt } => alt.clone(),
            _ => block.text.lines().next().unwrap_or_default().to_owned(),
        };
        let text = SharedString::from(text);
        let rem = window.rem_size();
        let width = self.scroll.bounds().size.width;
        div()
            .id(("block-grip", id as usize))
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .rounded(len(style::RADII.xs))
            .cursor_grab()
            .opacity(0.)
            .group_hover(group, |el| el.opacity(1.))
            .hover(|el| el.bg(c.neutral_3))
            // A press on the grip must not take the keyboard from the block being typed in.
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
                this.drop = None;
            }))
            .on_drag(DraggedBlock(id), move |_, _, _, cx| {
                cx.new(|_| DragPreview { text: text.clone(), rem, width })
            })
            .child(svg().path(ICON_DOTS_SIX_VERTICAL).flex_none().size(len(text::XS.line)).text_color(c.neutral_8))
    }

    /// A press under the last block continues it.
    fn focus_end(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let last = self.doc.blocks.last().expect("a doc is never empty");
        self.place(Caret::at(last.id, last.text.len()), window, cx);
    }

    fn row(&self, block: &Block, row: Row, c: &Colors, window: &Window, cx: &mut Context<Self>) -> Div {
        let id = block.id;
        if !block.kind.is_text() {
            return self.image_row(block, c, window, cx);
        }
        let marker = match block.kind {
            Kind::Bullet => Some(Marker::Bullet),
            Kind::Numbered => row.number.map(|n| Marker::Number(n as u32)),
            Kind::Task { checked } => Some(Marker::Task { index: 0, checked }),
            _ => None,
        };
        let gutter = marker.map(|marker| {
            let gutter = div().flex_none().w(len(card_text::marker_gutter(marker))).text_style(text::S);
            match marker {
                Marker::Bullet => gutter.child("•"),
                Marker::Number(n) => gutter.child(format!("{n}.")),
                Marker::Task { checked, .. } => gutter.pt(len((text::S.line - CHECKBOX) / 2.0)).child(
                    node_view::checkbox(("block-task", id as usize), checked, c)
                        .on_click(cx.listener(move |this, _, _, cx| this.toggle_task(id, cx))),
                ),
            }
        });

        let (style, face): (TextStyle, FontWeight) = match block.kind {
            Kind::Heading(level) => heading(level),
            Kind::Code { .. } | Kind::Raw => (card_text::CODE, weight::REGULAR),
            _ => (text::S, weight::REGULAR),
        };
        let source = matches!(block.kind, Kind::Code { .. } | Kind::Raw);
        let known: Vec<String> = self.link_targets.iter().map(|t| t.to_lowercase()).collect();
        let (link, dangling) = (c.color_1, c.neutral_7);
        let editor = cx.entity().downgrade();
        let departed = self.departed.clone().filter(|(at, _)| *at == id).map(|(_, range)| range);
        let input = Textarea::new(&self.inputs[&id].state)
            .token(move |token, _, _| {
                let title = token.token().id();
                let color = if known.iter().any(|k| k == title.as_ref()) { link } else { dangling };
                div()
                    .when(departed.as_ref() == Some(&token.range()), |el| el.opacity(0.))
                    .h(token.line_height())
                    .flex()
                    .items_center()
                    .text_color(color)
                    .cursor_pointer()
                    .when(token.is_selected(), |el| el.bg(style::transparent(link)))
                    .child(token.token().label().clone())
            })
            .on_token_click(move |click, _, cx| {
                let event = BlockEditorEvent::OpenLink {
                    title: click.token().id().to_string(),
                    label: click.token().label().clone(),
                    bounds: click.bounds(),
                };
                let range = click.range();
                editor
                    .update(cx, |this, cx| {
                        this.departed = Some((id, range));
                        cx.emit(event)
                    })
                    .ok();
            })
            .appearance(false)
            .xsmall()
            .text_style(style)
            .font_weight(face)
            .when(source, |el| el.font_family(cx.theme().mono_font_family.clone()))
            .when(block.kind == Kind::Raw, |el| el.text_color(c.neutral_7))
            .when(matches!(block.kind, Kind::Heading(1 | 2)), |el| el.text_color(c.neutral_10));
        let field = div().flex_1().min_w_0().child(input).map(|el| match &block.kind {
            Kind::Code { lang } => el
                .relative()
                .p(len(CODE_PAD))
                .rounded(len(style::RADII.s))
                .bg(c.neutral_3)
                .when(!lang.is_empty(), |el| {
                    el.child(
                        div()
                            .absolute()
                            .top(len(CODE_PAD))
                            .right(len(CODE_PAD))
                            .text_style(card_text::CODE)
                            .text_color(c.neutral_7)
                            .child(SharedString::from(lang.clone())),
                    )
                }),
            _ => el,
        });
        let indent = space::S * row.depth as f32;
        let group = SharedString::from(format!("block-{id}"));
        // A heading starts a section: room above it, more for a higher level.
        // The body's first row has none of that: it keeps M from the title
        // it follows, which stands apart from the body it names.
        let first = self.doc.blocks[0].id == id;
        let above = match (first, &block.kind) {
            (true, _) if self.title.is_some() => space::M,
            (true, _) => 0.0,
            (false, Kind::Heading(level)) => heading_space(*level),
            (false, _) => 0.0,
        };
        // Beside the row's first line of text.
        let grip = div()
            .absolute()
            .left(len(indent))
            .top(len(if matches!(block.kind, Kind::Code { .. }) { CODE_PAD } else { 0.0 } + above))
            .w(len(GRIP_W))
            .h(len(style.line))
            .child(self.grip(block, group.clone(), c, window, cx));
        div()
            .group(group)
            .relative()
            .flex_none()
            .flex()
            .items_start()
            .pt(len(above))
            .pl(len(GUTTER + indent))
            .child(grip)
            .children(gutter)
            .child(field)
    }

    /// A picture at the width of the text, never enlarged past its own size.
    /// A button over its corner, shown on hover, takes it out.
    fn image_row(&self, block: &Block, c: &Colors, window: &Window, cx: &mut Context<Self>) -> Div {
        let id = block.id;
        let group = SharedString::from(format!("block-{id}"));
        let grip = div().absolute().left_0().top_0().w(len(GRIP_W)).h(len(text::S.line)).child(self.grip(
            block,
            group.clone(),
            c,
            window,
            cx,
        ));
        let remove = div()
            .id(("block-image-remove", id as usize))
            .absolute()
            .top(len(space::XS))
            .right(len(space::XS))
            .size(len(text::S.line))
            .flex()
            .items_center()
            .justify_center()
            .rounded(len(style::RADII.xs))
            .bg(c.popup)
            .shadow(style::shadow_m(c))
            .cursor_pointer()
            .opacity(0.)
            .group_hover(group.clone(), |el| el.opacity(1.))
            .hover(|el| el.bg(c.neutral_3))
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .on_click(cx.listener(move |this, _, _, cx| this.remove_image(id, cx)))
            .child(svg().path(ICON_X).size(len(text::XS.line)).text_color(c.neutral_8));
        let size = *self
            .picture_sizes
            .borrow_mut()
            .entry(block.text.clone())
            .or_insert_with(|| brain_core::image_size(std::path::Path::new(&block.text)));
        // The frame holds the picture's shape, as wide as the text allows but
        // never past the file's own width or PAGE_IMAGE_MAX_HEIGHT. The image
        // fills it exactly: an img with only a width takes its file's pixel
        // height and floats inside it.
        let frame = match size {
            Some((w, h)) => div()
                .relative()
                .w_full()
                .max_w(len(w.min(PAGE_IMAGE_MAX_HEIGHT * w / h)))
                .aspect_ratio(w / h)
                .child(img(PathBuf::from(&block.text)).absolute().top_0().left_0().size_full().rounded(len(style::RADII.s))),
            None => div().relative().child(img(PathBuf::from(&block.text)).max_w_full().rounded(len(style::RADII.s))),
        };
        let picture = div().flex_1().min_w_0().child(frame.child(remove));
        div().group(group).relative().flex_none().flex().pl(len(GUTTER)).child(grip).child(picture)
    }

    /// The line in the gap above or below a row, where the dragged block would land.
    fn drop_line(&self, block: &Block, c: &Colors, cx: &App) -> Option<Div> {
        let place = self.drop.filter(|_| cx.has_active_drag())?;
        let line = div().absolute().left(len(GUTTER)).right_0().h(len(DROP_LINE)).bg(c.color_1);
        // Centered in the gap between two rows. Nothing is above the first row
        // of a body without a title, and the line would be clipped there.
        let outside = len(-(space::XXS + DROP_LINE) / 2.0);
        let topmost = self.title.is_none() && self.doc.blocks[0].id == block.id;
        match place {
            Place::Before(id) if id == block.id && topmost => Some(line.top_0()),
            Place::Before(id) if id == block.id => Some(line.top(outside)),
            Place::After(id) if id == block.id => Some(line.bottom(outside)),
            _ => None,
        }
    }

    /// Hangs under its block's row, styled like the palette's rows. Deferred so
    /// the card's clipping and the rows below do not hide it.
    fn menu_view(
        &self,
        menu: &Menu,
        row: Bounds<Pixels>,
        c: &Colors,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let (block, trigger, highlighted) = (menu.block, menu.trigger, menu.highlighted);
        let groups: Vec<Option<&'static str>> = menu.choices.iter().map(Choice::group).collect();
        let rows = menu.choices.iter().cloned().enumerate().map(|(ix, choice)| {
            // A group's heading rides on its first row, so the scroll
            // container's children stay one per choice.
            let heading = groups[ix].filter(|g| ix == 0 || groups[ix - 1] != Some(*g));
            let lit = ix == highlighted;
            let row_highlight = Highlight::Tracked(lit);
            let edge = |on_accent: bool| if on_accent { style::transparent(c.on_color_1) } else { c.neutral_4 };
            let tile = div()
                .flex_none()
                .size(len(text::S.line))
                .flex()
                .items_center()
                .justify_center()
                .rounded(len(style::RADII.xs))
                .border_1()
                .border_color(edge(lit))
                .child(on_row(svg().path(choice.icon()).size(len(text::XS.size)), c.neutral_8, row_highlight, c));
            let row = menu_row(("slash-row", ix), row_highlight, c)
                .on_mouse_move(cx.listener(move |this, _, _, cx| {
                    if let Popup::Open { highlighted, .. } = &mut this.popup
                        && *highlighted != ix
                    {
                        *highlighted = ix;
                        cx.notify();
                    }
                }))
                .p(len(space::XS))
                .flex()
                .items_center()
                .gap(len(space::XS))
                .child(tile)
                .child(div().flex_1().min_w_0().truncate().child(choice.label()))
                .child(on_row(div().flex_none().ml(len(space::S)).text_style(text::XS), c.neutral_7, row_highlight, c).child(choice.hint()))
                .on_click(cx.listener(move |this, _, window, cx| this.pick(block, trigger, choice.clone(), window, cx)));
            div().flex_none().flex().flex_col().children(heading.map(|g| menu_heading(g, ix == 0, c))).child(row)
        });
        let menu = div()
            .id("slash-menu")
            .occlude()
            .min_w(len(MENU_WIDTH))
            .max_h(len(MENU_HEIGHT))
            .overflow_y_scroll()
            .track_scroll(&self.menu_scroll)
            .flex()
            .flex_col()
            .gap(len(space::XXS))
            .p(len(MENU_PADDING))
            .map(|el| menu_surface(el, c))
            .text_style(text::S)
            .text_color(c.neutral_10)
            // A press on the menu must not reach the canvas or take the keyboard from the block.
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .children(rows);
        // Below the row, or above it when that has more room: never over it.
        let gap = len(space::XXS).to_pixels(window.rem_size());
        deferred(anchored().anchor(Anchor::TopLeft).attach(row, Anchor::BottomLeft).offset(point(px(0.), gap)).child(menu))
    }
}

impl Render for BlockEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = style::colors(cx);
        let menu = self.menu(window, cx);
        let mut rows = Vec::with_capacity(self.doc.blocks.len());
        for (ix, (block, row)) in self.doc.blocks.iter().zip(self.doc.rows()).enumerate() {
            let menu = menu.as_ref().filter(|open| open.block == block.id).and_then(|open| {
                // The row's bounds are last frame's. A row drawn for the first
                // time has none yet, so the menu waits one frame for them.
                let Some(bounds) = self.scroll.bounds_for_item(self.item(ix)) else {
                    window.request_animation_frame();
                    return None;
                };
                Some(self.menu_view(open, bounds, &c, window, cx))
            });
            let line = self.drop_line(block, &c, cx);
            rows.push(self.row(block, row, &c, window, cx).children(menu).children(line));
        }
        let title = self.title.as_ref().map(|title| {
            // Sized like a block's input, so the title lines up with the text
            // under it. That size is shorter than a line of the title's type.
            let (style, face) = PAGE_TITLE;
            let input = Input::new(title)
                .appearance(false)
                .xsmall()
                .text_style(style)
                .font_weight(face)
                .text_color(c.neutral_10)
                .min_h(len(style.line));
            let title = div().flex_none().pl(len(GUTTER)).when(self.title_hidden, |el| el.opacity(0.)).child(input);
            self.page_head(title, &c, cx)
        });
        let page = self.title.is_some();
        div()
            .id("blocks")
            .key_context(CONTEXT)
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .flex()
            .flex_col()
            .gap(len(space::XXS))
            .pr(len(space::XXS))
            .when(page, |el| {
                el.pt(len(PAGE_PAD)).pb(len(PAGE_PAD)).pl(len(PAGE_PAD - GUTTER)).pr(len(PAGE_PAD + space::XXS))
            })
            .text_color(c.neutral_8)
            .capture_action(cx.listener(Self::enter))
            .capture_action(cx.listener(Self::escape))
            .capture_action(cx.listener(Self::backspace))
            .capture_action(cx.listener(Self::paste))
            .on_drop(cx.listener(Self::files_dropped))
            .capture_action(cx.listener(|this, _: &MoveBlockUp, window, cx| this.shift(false, window, cx)))
            .capture_action(cx.listener(|this, _: &MoveBlockDown, window, cx| this.shift(true, window, cx)))
            .on_drag_move(cx.listener(|this, event: &DragMoveEvent<DraggedBlock>, _, cx| {
                this.drag_moved(event, cx)
            }))
            .on_drop(cx.listener(Self::dropped))
            .children(title)
            .capture_action(cx.listener(|this, _: &Delete, window, cx| {
                this.command(Command::Delete, window, cx)
            }))
            .capture_action(cx.listener(|this, _: &IndentInline, window, cx| {
                this.command(Command::Indent, window, cx)
            }))
            .capture_action(cx.listener(|this, _: &OutdentInline, window, cx| {
                this.command(Command::Outdent, window, cx)
            }))
            .capture_action(cx.listener(|this, _: &MoveUp, window, cx| this.vertical(false, window, cx)))
            .capture_action(cx.listener(|this, _: &MoveDown, window, cx| this.vertical(true, window, cx)))
            .capture_action(cx.listener(|this, _: &MoveLeft, window, cx| this.horizontal(false, window, cx)))
            .capture_action(cx.listener(|this, _: &MoveRight, window, cx| this.horizontal(true, window, cx)))
            .children(rows)
            .child(
                div()
                    .flex_1()
                    .min_h(len(space::L))
                    .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| {
                        this.focus_end(window, cx)
                    })),
            )
    }
}

/// The files among `paths` an image block can draw.
fn pictures(paths: &[PathBuf]) -> Vec<ImageSource> {
    paths
        .iter()
        .filter(|path| crate::canvas::image_extension(&path.to_string_lossy()).is_some())
        .map(|path| ImageSource::File(path.clone()))
        .collect()
}

/// A picture as a file a cover can be read from: a pasted one is written to
/// the temp folder first, as the store copies covers from a path.
fn picture_file(picture: ImageSource) -> Option<PathBuf> {
    match picture {
        ImageSource::File(path) => Some(path),
        ImageSource::Bytes { bytes, ext } => {
            let dir = std::env::temp_dir().join("brainstorm-covers");
            let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos();
            let path = dir.join(format!("pasted-{stamp}.{ext}"));
            match std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&path, bytes)) {
                Ok(()) => Some(path),
                Err(e) => {
                    eprintln!("brain: pasting a cover: {e}");
                    None
                }
            }
        }
    }
}

/// Makes each `[[Title]]` in the input one atomic piece that shows its title.
/// The text keeps the brackets, so the stored markdown does not change.
fn link_tokens(state: &Entity<TextareaState>, cx: &mut App) {
    state.update(cx, |state, cx| {
        let text = state.value();
        let caret = state.selected_range();
        let inside = |r: &std::ops::Range<usize>| [caret.start, caret.end].iter().any(|&at| r.start < at && at < r.end);
        let mut content = InputContent::new(text.clone());
        for link in brain_core::wiki_links(&text).into_iter().filter(|l| !inside(&l.range)) {
            let token = InlineToken::new(link.title.to_lowercase(), text[link.range.clone()].to_owned())
                .with_label(link.shown.to_owned());
            if let Ok(with) = content.clone().with_token(link.range, token) {
                content = with;
            }
        }
        let _ = state.set_tokens(content, cx);
    });
}
