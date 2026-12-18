//! Card text laid out once, in world units at zoom 1.
//!
//! Wrapping text freshly at every zoom level moves line breaks, because the
//! system font's tracking changes with point size. Here the breaks are decided
//! at the reference size; the card then paints each visual line without
//! wrapping at the zoomed size, so zooming only scales glyphs. Card heights
//! come from the same layout and are zoom-independent too.

use crate::style::{self, TextStyle, space, text, weight};
use brain_core::{LINK_SIZE, NOTE_SIZE, NodeKind, Origin, Shot};
use gpui::{App, FontStyle, FontWeight, SharedString, TextRun, Window, black, font, px};
use gpui_component::ActiveTheme as _;
use markdown::{
    ParseOptions,
    mdast::{ListItem, Node},
    to_mdast,
};
use std::ops::Range;

const TITLE_LINES: usize = 3;
pub const MAX_NOTE_HEIGHT: f32 = 480.0;
const LINK_BODY_LINES: f32 = 6.0;
/// A link with no picture is its text, so it gets more room for it.
const TEXT_LINK_BODY_LINES: f32 = 10.0;
/// The Open/Retry button row of a link or file footer.
pub const HOST_ROW_HEIGHT: f32 = 54.0;
/// Width over height of a picture that has not arrived yet.
const PENDING_ASPECT: f32 = 1.6;
/// The tallest a note's cover stands on its card, as width / height.
pub const COVER_ASPECT: f32 = 16.0 / 9.0;
/// A picture squeezed shorter than this to fit is left out instead: a
/// thumbnail that small reads as a glitch.
const BODY_IMAGE_MIN_HEIGHT: f32 = 3.0 * text::S.line;
/// An image's caption: its title, set as body text.
const CAPTION: (TextStyle, FontWeight) = (text::S, weight::REGULAR);
/// A group's name in its header: Body S medium, on one line.
const GROUP_TITLE: (TextStyle, FontWeight) = (text::S, weight::MEDIUM);
/// Fenced code: one step smaller than body text, in the monospace face.
pub const CODE: TextStyle = text::XS;
/// Space between a code block's fill and its text.
pub const CODE_PAD: f32 = space::XS;
/// A node touching this many edges is a hub.
const HUB_EDGES: usize = 3;
/// The `3/5` beside a title.
pub const PROGRESS: TextStyle = text::XS;
/// Side of a task item's checkbox: the theme's Checkbox scaled to a line of body text.
pub const CHECKBOX: f32 = space::S;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Prominence {
    Hub,
    Leaf,
}

impl Prominence {
    pub fn from_edge_count(edges: usize) -> Self {
        if edges >= HUB_EDGES { Self::Hub } else { Self::Leaf }
    }

    /// Hubs read larger.
    pub fn title(self) -> (TextStyle, FontWeight) {
        match self {
            Self::Leaf => (text::M, weight::HEAVY),
            Self::Hub => (text::L, weight::HEAVY),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Marks {
    pub strong: bool,
    pub emphasis: bool,
    pub code: bool,
    pub link: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub text: String,
    pub marks: Marks,
}

/// What a list item shows before its text.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Marker {
    Bullet,
    Number(u32),
    /// A GFM task item. `index` counts task items in document order, the same
    /// order `toggle_task` uses.
    Task { index: usize, checked: bool },
}

#[derive(Clone, Debug, PartialEq)]
pub enum BlockKind {
    Paragraph,
    Heading,
    Item { marker: Marker, depth: usize },
    /// A fenced block. Its text is in `lines`, whitespace kept; `spans` is empty.
    Code { lang: Option<String>, lines: Vec<String> },
    /// A picture on disk, on a line of its own; `spans` is empty.
    Image { path: String },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub kind: BlockKind,
    pub spans: Vec<Span>,
}

pub fn parse(src: &str) -> Vec<Block> {
    let Ok(root) = to_mdast(src, &ParseOptions::gfm()) else {
        let text = src.replace('\n', " ");
        return vec![Block { kind: BlockKind::Paragraph, spans: vec![plain(text)] }];
    };
    let mut out = Vec::new();
    blocks(&root, 0, &task_offsets(&root), &mut out);
    out
}

/// Flips the `index`-th task item (document order) between `[ ]` and `[x]`.
/// `None` when the source has no such item.
pub fn toggle_task(src: &str, index: usize) -> Option<String> {
    let root = to_mdast(src, &ParseOptions::gfm()).ok()?;
    let item = *task_offsets(&root).get(index)?;
    // An item starts at its list marker, which never holds a bracket.
    let state = item + src.get(item..)?.find('[')? + 1;
    let flipped = match src.get(state..)?.chars().next()? {
        ' ' => "x",
        'x' | 'X' => " ",
        _ => return None,
    };
    let mut out = src.to_owned();
    out.replace_range(state..state + 1, flipped);
    Some(out)
}

/// Source byte offset of every task item, in document order. Both the painted
/// checkboxes and `toggle_task` number task items by their place in this list.
fn task_offsets(root: &Node) -> Vec<usize> {
    fn collect(node: &Node, out: &mut Vec<usize>) {
        if let Node::ListItem(ListItem { checked: Some(_), position: Some(at), .. }) = node {
            out.push(at.start.offset);
        }
        node.children().into_iter().flatten().for_each(|child| collect(child, out));
    }
    let mut out = Vec::new();
    collect(root, &mut out);
    out
}

fn plain(text: String) -> Span {
    Span { text, marks: Marks::default() }
}

fn blocks(node: &Node, depth: usize, tasks: &[usize], out: &mut Vec<Block>) {
    match node {
        Node::Root(_) | Node::Blockquote(_) => {
            node.children().into_iter().flatten().for_each(|child| blocks(child, depth, tasks, out));
        }
        Node::Paragraph(paragraph) => match paragraph.children.as_slice() {
            [Node::Image(image)] if image.url.starts_with('/') => {
                out.push(Block { kind: BlockKind::Image { path: image.url.clone() }, spans: vec![] })
            }
            _ => out.push(Block { kind: BlockKind::Paragraph, spans: inlines(node) }),
        },
        Node::Heading(_) => out.push(Block { kind: BlockKind::Heading, spans: inlines(node) }),
        Node::List(list) => {
            let first = list.start.unwrap_or(1);
            for (i, item) in list.children.iter().enumerate() {
                let task = match item {
                    Node::ListItem(ListItem { checked: Some(checked), position: Some(at), .. }) => {
                        tasks
                            .binary_search(&at.start.offset)
                            .ok()
                            .map(|index| Marker::Task { index, checked: *checked })
                    }
                    _ => None,
                };
                let marker = task.unwrap_or(if list.ordered {
                    Marker::Number(first + i as u32)
                } else {
                    Marker::Bullet
                });
                item_blocks(item, marker, depth, tasks, out);
            }
        }
        Node::Code(code) => out.push(Block {
            kind: BlockKind::Code {
                lang: code.lang.clone(),
                lines: code.value.lines().map(str::to_owned).collect(),
            },
            spans: vec![],
        }),
        Node::ThematicBreak(_) | Node::Definition(_) => {}
        _ => {
            let spans = inlines(node);
            if !spans.is_empty() {
                out.push(Block { kind: BlockKind::Paragraph, spans });
            }
        }
    }
}

fn item_blocks(item: &Node, marker: Marker, depth: usize, tasks: &[usize], out: &mut Vec<Block>) {
    let mut marker = Some(marker);
    for child in item.children().into_iter().flatten() {
        match child {
            Node::List(_) => blocks(child, depth + 1, tasks, out),
            // Only an item's first paragraph carries its marker.
            Node::Paragraph(_) => match marker.take() {
                Some(marker) => out.push(Block {
                    kind: BlockKind::Item { marker, depth },
                    spans: inlines(child),
                }),
                None => out.push(Block { kind: BlockKind::Paragraph, spans: inlines(child) }),
            },
            other => blocks(other, depth, tasks, out),
        }
    }
}

fn inlines(node: &Node) -> Vec<Span> {
    let mut out = Vec::new();
    collect_inlines(node, Marks::default(), &mut out);
    out
}

fn collect_inlines(node: &Node, marks: Marks, out: &mut Vec<Span>) {
    let mut push = |text: &str, marks: Marks| {
        if !text.is_empty() {
            out.push(Span { text: text.replace('\n', " "), marks });
        }
    };
    match node {
        Node::Text(t) => {
            for (text, linked) in wiki_links(&t.value) {
                push(text, Marks { link: marks.link || linked, ..marks });
            }
        }
        Node::InlineCode(t) => push(&t.value, Marks { code: true, ..marks }),
        Node::Break(_) => push(" ", marks),
        Node::Html(t) => push(&t.value, marks),
        Node::Strong(_) => recurse(node, Marks { strong: true, ..marks }, out),
        Node::Emphasis(_) => recurse(node, Marks { emphasis: true, ..marks }, out),
        Node::Link(_) => recurse(node, Marks { link: true, ..marks }, out),
        _ => recurse(node, marks, out),
    }
}

fn wiki_links(text: &str) -> Vec<(&str, bool)> {
    let mut out = Vec::new();
    let mut plain = 0;
    for link in brain_core::wiki_links(text) {
        if plain < link.range.start {
            out.push((&text[plain..link.range.start], false));
        }
        out.push((link.shown, true));
        plain = link.range.end;
    }
    if plain < text.len() || out.is_empty() {
        out.push((&text[plain..], false));
    }
    out
}

fn recurse(node: &Node, marks: Marks, out: &mut Vec<Span>) {
    for child in node.children().into_iter().flatten() {
        collect_inlines(child, marks, out);
    }
}

/// One visual line: text that already fits the card's width.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub text: SharedString,
    /// Byte length and marks of consecutive pieces; the lengths sum to `text.len()`.
    pub runs: Vec<(usize, Marks)>,
    /// World units the text is pushed in from the left edge of the body.
    pub indent: f32,
    pub marker: Option<Marker>,
}

#[derive(Clone, Debug, Default)]
pub struct Title {
    pub lines: Vec<Line>,
    /// The last line then holds all the remaining text, to be ellipsized.
    pub clamped: bool,
    pub height: f32,
    pub style: TextStyle,
    pub weight: FontWeight,
}

#[derive(Clone, Debug)]
pub struct BodyLine {
    pub line: Line,
    pub top: f32,
    /// A line of a fenced block: painted in `CODE`, monospace.
    pub code: bool,
    /// A line of a heading: painted in HEADING_WEIGHT, the weight it was wrapped at.
    pub heading: bool,
}

/// A heading in a card keeps the body's size and stands out by its weight
/// and color, staying lighter than the card's title over it.
pub const HEADING_WEIGHT: FontWeight = weight::MEDIUM;

impl BodyLine {
    pub fn style(&self) -> TextStyle {
        if self.code { CODE } else { text::S }
    }
}

/// The fill behind one fenced block.
#[derive(Clone, Debug, PartialEq)]
pub struct CodeBox {
    pub top: f32,
    pub height: f32,
    /// The fence's info string. It has its own row above the code.
    pub lang: Option<SharedString>,
}

/// Done and total task items of a body.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Progress {
    pub done: usize,
    pub total: usize,
}

impl Progress {
    fn of(blocks: &[Block]) -> Option<Self> {
        let states = blocks.iter().filter_map(|b| match b.kind {
            BlockKind::Item { marker: Marker::Task { checked, .. }, .. } => Some(checked),
            _ => None,
        });
        let (done, total) = states.fold((0, 0), |(done, total), c| (done + c as usize, total + 1));
        (total > 0).then_some(Self { done, total })
    }

    pub fn label(self) -> String {
        format!("{}/{}", self.done, self.total)
    }
}

/// A picture in a body, whole and at its own shape, at the text's left edge.
#[derive(Clone, Debug, PartialEq)]
pub struct ImageBox {
    pub top: f32,
    pub width: f32,
    pub height: f32,
    pub path: SharedString,
}

#[derive(Clone, Debug, Default)]
pub struct Body {
    pub lines: Vec<BodyLine>,
    pub code_boxes: Vec<CodeBox>,
    pub images: Vec<ImageBox>,
    /// Lines that did not fit were dropped.
    pub clipped: bool,
    pub height: f32,
}

#[derive(Clone, Debug)]
pub struct CardLayout {
    pub title: Title,
    pub body: Body,
    /// Shown beside the title when the body has task items.
    pub progress: Option<Progress>,
    /// Height of the picture area above the text: a link's or file's
    /// preview, or a note's cover. Zero when there is none.
    pub preview: f32,
    /// What the card needs, in world units. Zoom does not change it. `None`
    /// for a node that keeps the height it was given.
    pub height: Option<f32>,
}

/// What decides a card's size, per node kind.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CardKind {
    Note,
    /// `aspect` is width over height of the page capture.
    Link { aspect: f32 },
    /// A link with no picture, a tweet: its text stands in under the title.
    TextLink,
    Image { aspect: f32 },
    /// `thumb` is the Quick Look thumbnail's aspect, once there is one.
    File { thumb: Option<f32> },
    Group,
    /// A shape is as large as the user drew it; only its title is laid out.
    Shape,
}

impl CardKind {
    pub fn of(kind: &NodeKind) -> Self {
        let aspect = |shot: &Shot| match shot {
            Shot::Ready { aspect, .. } => Some(*aspect),
            Shot::Pending | Shot::Capturing | Shot::NoPicture | Shot::Failed { .. } => None,
        };
        match kind {
            NodeKind::Note => Self::Note,
            NodeKind::Shape { .. } => Self::Shape,
            NodeKind::Group => Self::Group,
            NodeKind::Link { shot: Shot::NoPicture, .. } => Self::TextLink,
            NodeKind::Link { shot, .. } => Self::Link { aspect: aspect(shot).unwrap_or(PENDING_ASPECT) },
            NodeKind::Image { shot, .. } => Self::Image { aspect: aspect(shot).unwrap_or(PENDING_ASPECT) },
            NodeKind::File { shot, .. } => Self::File { thumb: aspect(shot) },
        }
    }

    /// Whether the markdown body is shown and edited. The others edit a title only.
    pub fn has_body(self) -> bool {
        match self {
            Self::Note | Self::Link { .. } | Self::TextLink => true,
            Self::Image { .. } | Self::File { .. } | Self::Group | Self::Shape => false,
        }
    }
}

/// What a layout depends on; unchanged means the cached layout still holds.
#[derive(Clone, Debug, PartialEq)]
pub struct LayoutKey {
    pub title: String,
    pub body: String,
    /// What a `TextLink` shows above `body`: the text of the page it points at.
    pub excerpt: String,
    pub width: f32,
    pub kind: CardKind,
    pub prominence: Prominence,
    /// The inline editor is open on this card and needs room for its inputs.
    pub editing: bool,
    /// A note's cover picture, on disk.
    pub cover: Option<String>,
    pub origin: Origin,
}

/// Claude's cards carry its mark, a sparkle and its name, beside the counter.
pub fn shows_mark(origin: Origin, kind: CardKind) -> bool {
    origin == Origin::Claude && !matches!(kind, CardKind::Group | CardKind::Shape)
}

/// The gap between the mark's sparkle and its name.
pub const MARK_GAP: f32 = 4.0;
/// The mark's name, set in `PROGRESS` at `MARK_WEIGHT`.
pub const MARK_NAME: &str = "Claude";
pub const MARK_WEIGHT: FontWeight = weight::HEAVY;

fn mark_room(measure: &Measure) -> f32 {
    PROGRESS.size + MARK_GAP + measure.width_in(MARK_NAME, PROGRESS, MARK_WEIGHT)
}

/// How wide Claude's mark runs, in world units at zoom 1.
#[cfg(test)]
pub fn mark_width(window: &Window, cx: &App) -> f32 {
    mark_room(&Measure { window, sans: style::family().into(), mono: cx.theme().mono_font_family.clone() })
}

pub fn layout(key: &LayoutKey, window: &Window, cx: &App) -> CardLayout {
    let content = (key.width - 2.0 * space::M).max(1.0);
    let measure = Measure {
        window,
        sans: style::family().into(),
        mono: cx.theme().mono_font_family.clone(),
    };
    // The stand-in for a blank title, the title's face, and its line limit.
    let (untitled, face, title_lines) = match key.kind {
        CardKind::Note | CardKind::Link { .. } | CardKind::TextLink | CardKind::File { .. } => {
            ("Untitled", key.prominence.title(), TITLE_LINES)
        }
        CardKind::Image { .. } => ("", CAPTION, TITLE_LINES),
        CardKind::Shape => ("", key.prominence.title(), TITLE_LINES),
        CardKind::Group => ("Untitled", GROUP_TITLE, 1),
    };
    let mut blocks = if key.kind.has_body() { parse(&key.body) } else { vec![] };
    let progress = Progress::of(&blocks);
    // Plain paragraphs, not markdown: a tweet's `- ` or `#` is not a list or a heading.
    if key.kind == CardKind::TextLink && !key.editing {
        let lines = key.excerpt.lines().filter(|l| !l.trim().is_empty());
        blocks.splice(0..0, lines.map(|l| Block { kind: BlockKind::Paragraph, spans: vec![plain(l.to_owned())] }));
    }
    let badge_parts = [
        shows_mark(key.origin, key.kind).then(|| mark_room(&measure)),
        progress.map(|p| measure.width(&p.label(), PROGRESS)),
    ];
    let badge: f32 = badge_parts.iter().flatten().map(|w| space::XS + w).sum();
    let shown = if key.title.trim().is_empty() { untitled } else { &key.title };
    let title = measure.title(shown, (content - badge).max(1.0), face, title_lines);

    let body_room = match key.kind {
        CardKind::Note => MAX_NOTE_HEIGHT - 2.0 * space::M - title.height - space::XS,
        CardKind::Link { .. } => LINK_BODY_LINES * text::S.line,
        CardKind::TextLink => TEXT_LINK_BODY_LINES * text::S.line,
        CardKind::Image { .. } | CardKind::File { .. } | CardKind::Group | CardKind::Shape => 0.0,
    };
    let body = measure.body(&blocks, content, body_room);
    let with_body = if body.height == 0.0 { 0.0 } else { space::XS + body.height };
    let text_height = space::M + title.height + with_body + space::M;
    // Separator, text and the button row, under a link's or file's picture.
    let footer = space::XXS + text_height + HOST_ROW_HEIGHT + space::M;
    let roomy = |height: f32, min: f32| if key.editing { height.max(min) } else { height };
    let (preview, height) = match key.kind {
        // The cover spans the card edge to edge: at its own shape when it is
        // wide, and a taller one is a band of COVER_ASPECT, cropped about its
        // center, so a portrait cover does not stretch the card. The text
        // under it keeps its own room.
        CardKind::Note => {
            let cover = key.cover.as_deref().map_or(0.0, |path| {
                let aspect = brain_core::image_aspect(std::path::Path::new(path)).unwrap_or(PENDING_ASPECT);
                key.width / aspect.max(COVER_ASPECT)
            });
            (cover, Some(cover + roomy(text_height, NOTE_SIZE.1)))
        }
        CardKind::Link { aspect } => {
            // A page's capture is wide; a PDF's first page is tall, and is cut to a square as a file's is.
            let preview = (key.width / aspect).min(key.width);
            (preview, Some(roomy(preview + footer, LINK_SIZE.1)))
        }
        // No picture and no separator over the text.
        CardKind::TextLink => (0.0, Some(roomy(footer - space::XXS, LINK_SIZE.1))),
        CardKind::Image { aspect } => {
            let preview = key.width / aspect;
            let caption = if title.lines.is_empty() { 0.0 } else { 2.0 * space::S + title.height };
            (preview, Some(preview + roomy(caption, 2.0 * space::S + CAPTION.0.line)))
        }
        CardKind::File { thumb } => {
            // A tall page is cut to a square so the card stays a card.
            let preview = thumb.map_or(key.width / PENDING_ASPECT, |a| (key.width / a).min(key.width));
            (preview, Some(preview + footer))
        }
        // A frame is as tall as the user made it.
        CardKind::Group | CardKind::Shape => (0.0, None),
    };
    CardLayout { title, body, progress, preview, height }
}

/// How wide `text` runs on one line in the app's sans face, in world units at zoom 1.
pub fn text_width(text: &str, style: TextStyle, window: &Window, cx: &App) -> f32 {
    Measure { window, sans: style::family().into(), mono: cx.theme().mono_font_family.clone() }.width(text, style)
}

/// `text` broken between words to `width` in at most `max_lines` lines of
/// the app's sans face; when clamped, the last line holds the rest of it, to
/// be ellipsized.
pub fn wrap_title(text: &str, width: f32, style: TextStyle, weight: FontWeight, max_lines: usize, window: &Window, cx: &App) -> Title {
    Measure { window, sans: style::family().into(), mono: cx.theme().mono_font_family.clone() }.title(text, width, (style, weight), max_lines)
}

struct Measure<'a> {
    window: &'a Window,
    sans: SharedString,
    mono: SharedString,
}

impl Measure<'_> {
    /// No lines at all for an empty title.
    fn title(
        &self,
        title: &str,
        width: f32,
        (style, weight): (TextStyle, FontWeight),
        max_lines: usize,
    ) -> Title {
        if title.is_empty() {
            return Title { style, weight, ..Title::default() };
        }
        let spans = [plain(title.replace('\n', " "))];
        let (lines, clamped) = self.wrap(&spans, width, style, weight, &self.sans, Some(max_lines));
        let height = lines.len() as f32 * style.line;
        Title { lines, clamped, height, style, weight }
    }

    fn width(&self, text: &str, style: TextStyle) -> f32 {
        self.width_in(text, style, weight::REGULAR)
    }

    fn width_in(&self, text: &str, style: TextStyle, weight: FontWeight) -> f32 {
        let run = TextRun {
            len: text.len(),
            font: face(&Marks::default(), weight, &self.sans),
            color: black(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line = self.window.text_system().shape_line(
            SharedString::from(text.to_owned()),
            px(style.size),
            &[run],
            None,
        );
        f32::from(line.width)
    }

    fn body(&self, blocks: &[Block], width: f32, max_height: f32) -> Body {
        let mut body = Body::default();
        let mut top = 0.0;
        for (i, block) in blocks.iter().enumerate() {
            // Consecutive list items sit flush, line after line.
            let flush = i > 0
                && matches!(blocks[i - 1].kind, BlockKind::Item { .. })
                && matches!(block.kind, BlockKind::Item { .. });
            if i > 0 && !flush {
                top += space::XS;
            }
            let fits = match &block.kind {
                BlockKind::Code { lang, lines } => {
                    self.code(&mut body, &mut top, lang.as_deref(), lines, width, max_height)
                }
                BlockKind::Image { path } => image(&mut body, &mut top, path, width, max_height),
                BlockKind::Paragraph | BlockKind::Heading | BlockKind::Item { .. } => {
                    self.prose(&mut body, &mut top, block, width, max_height)
                }
            };
            if !fits {
                body.clipped = true;
                break;
            }
        }
        body
    }

    /// Appends a wrapped text block at `top`. False when it ran out of room.
    fn prose(&self, body: &mut Body, top: &mut f32, block: &Block, width: f32, max_height: f32) -> bool {
        let (indent, marker) = match block.kind {
            BlockKind::Item { marker, depth } => (item_indent(marker, depth), Some(marker)),
            _ => (0.0, None),
        };
        let heading = block.kind == BlockKind::Heading;
        let base = if heading { HEADING_WEIGHT } else { weight::REGULAR };
        let (lines, _) = self.wrap(&block.spans, width - indent, text::S, base, &self.sans, None);
        for (n, mut line) in lines.into_iter().enumerate() {
            if *top + text::S.line > max_height {
                return false;
            }
            line.indent = indent;
            line.marker = marker.filter(|_| n == 0);
            body.lines.push(BodyLine { line, top: *top, code: false, heading });
            *top += text::S.line;
            body.height = *top;
        }
        true
    }

    /// Appends a fenced block and its fill at `top`. A block cut short keeps a
    /// fill around the lines that fit. False when it ran out of room.
    fn code(
        &self,
        body: &mut Body,
        top: &mut f32,
        lang: Option<&str>,
        lines: &[String],
        width: f32,
        max_height: f32,
    ) -> bool {
        let box_top = *top;
        let lang = lang.filter(|l| !l.is_empty());
        *top += CODE_PAD + if lang.is_some() { CODE.line } else { 0.0 };
        let first = body.lines.len();
        let mut fits = true;
        'lines: for source in lines {
            let spans = [plain(source.clone())];
            let inner = (width - 2.0 * CODE_PAD).max(1.0);
            let (wrapped, _) = self.wrap(&spans, inner, CODE, weight::REGULAR, &self.mono, None);
            for mut line in wrapped {
                if *top + CODE.line > max_height {
                    fits = false;
                    break 'lines;
                }
                line.indent = CODE_PAD;
                body.lines.push(BodyLine { line, top: *top, code: true, heading: false });
                *top += CODE.line;
            }
        }
        if fits {
            *top += CODE_PAD;
        }
        if fits || body.lines.len() > first {
            body.height = *top;
            body.code_boxes.push(CodeBox {
                top: box_top,
                height: *top - box_top,
                lang: lang.map(|l| SharedString::from(l.to_owned())),
            });
        }
        fits
    }

    /// Shapes `spans` at `style.size` and breaks them to `width`.
    fn wrap(
        &self,
        spans: &[Span],
        width: f32,
        style: TextStyle,
        base: FontWeight,
        family: &SharedString,
        max_lines: Option<usize>,
    ) -> (Vec<Line>, bool) {
        let text: String = spans.iter().map(|s| s.text.as_str()).collect();
        let marks: Vec<(usize, Marks)> = spans.iter().map(|s| (s.text.len(), s.marks)).collect();
        let starts = if text.is_empty() {
            vec![]
        } else {
            let runs: Vec<TextRun> = spans
                .iter()
                .map(|s| TextRun {
                    len: s.text.len(),
                    font: face(&s.marks, base, family),
                    color: black(),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                })
                .collect();
            self.line_starts(&text, &runs, width, style)
        };
        let (ranges, clamped) = split_ranges(&text, &starts, max_lines);
        let lines = ranges
            .into_iter()
            .map(|range| Line {
                text: SharedString::from(text[range.clone()].to_owned()),
                runs: slice_runs(&marks, range),
                indent: 0.0,
                marker: None,
            })
            .collect();
        (lines, clamped)
    }

    /// Byte offsets where the shaper starts each new line.
    fn line_starts(&self, text: &str, runs: &[TextRun], width: f32, style: TextStyle) -> Vec<usize> {
        let shaped = self.window.text_system().shape_text(
            SharedString::from(text.to_owned()),
            px(style.size),
            runs,
            Some(px(width)),
            None,
        );
        let Ok(lines) = shaped else { return vec![] };
        let Some(line) = lines.first() else { return vec![] };
        line.wrap_boundaries
            .iter()
            .map(|b| line.unwrapped_layout.runs[b.run_ix].glyphs[b.glyph_ix].index)
            .collect()
    }
}

/// Appends a picture at `top`, as wide as the text, or narrower at its own
/// shape when the room ends sooner. It is never cut. False when it did not
/// fit at its full size.
fn image(body: &mut Body, top: &mut f32, path: &str, width: f32, max_height: f32) -> bool {
    let aspect = brain_core::image_aspect(std::path::Path::new(path)).unwrap_or(PENDING_ASPECT);
    let full = width / aspect;
    let height = full.min(max_height - *top);
    if height < BODY_IMAGE_MIN_HEIGHT {
        return false;
    }
    body.images.push(ImageBox {
        top: *top,
        width: height * aspect,
        height,
        path: SharedString::from(path.to_owned()),
    });
    *top += height;
    body.height = *top;
    height == full
}

/// How far an item's text sits from the body's left edge. The marker hangs in
/// the gutter to its left; a checkbox is wider than a bullet.
fn item_indent(marker: Marker, depth: usize) -> f32 {
    space::S * (depth + 1) as f32 + marker_gutter(marker) - space::S
}

/// Width of the gutter a marker hangs in, left of its item's text.
pub fn marker_gutter(marker: Marker) -> f32 {
    match marker {
        Marker::Bullet | Marker::Number(_) => space::S,
        Marker::Task { .. } => CHECKBOX + space::XS,
    }
}

fn face(marks: &Marks, base: FontWeight, family: &SharedString) -> gpui::Font {
    let mut f = font(family.clone());
    f.features = style::features();
    f.weight = if marks.strong { weight::HEAVY } else { base };
    if marks.emphasis {
        f.style = FontStyle::Italic;
    }
    f
}

/// Byte ranges of the visual lines that start at `starts` (ascending). Spaces
/// at the end of a line, and at the start of a continuation, are dropped. With
/// `max_lines`, the last allowed line takes all the remaining text and the
/// flag says so.
fn split_ranges(text: &str, starts: &[usize], max_lines: Option<usize>) -> (Vec<Range<usize>>, bool) {
    let mut bounds = vec![0];
    bounds.extend_from_slice(starts);
    bounds.push(text.len());
    let mut ranges: Vec<Range<usize>> = bounds
        .windows(2)
        .enumerate()
        .map(|(i, w)| {
            let piece = &text[w[0]..w[1]];
            let lead = if i == 0 { 0 } else { piece.len() - piece.trim_start().len() };
            let start = w[0] + lead;
            start..(w[0] + piece.trim_end().len()).max(start)
        })
        .collect();
    let mut clamped = false;
    if let Some(max) = max_lines.filter(|max| ranges.len() > *max) {
        let end = text.trim_end().len();
        ranges.truncate(max);
        if let Some(last) = ranges.last_mut() {
            last.end = end;
        }
        clamped = true;
    }
    (ranges, clamped)
}

/// The part of `runs` (consecutive byte lengths) inside `range`, rebased to it.
fn slice_runs(runs: &[(usize, Marks)], range: Range<usize>) -> Vec<(usize, Marks)> {
    let mut out = Vec::new();
    let mut at = 0;
    for (len, marks) in runs {
        let (start, end) = (at.max(range.start), (at + len).min(range.end));
        if start < end {
            out.push((end - start, *marks));
        }
        at += len;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A PNG with only the header `imagesize` reads, `w` by `h` pixels.
    fn png(dir: &std::path::Path, w: u32, h: u32) -> String {
        let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        bytes.extend_from_slice(&w.to_be_bytes());
        bytes.extend_from_slice(&h.to_be_bytes());
        bytes.extend_from_slice(&[8, 2, 0, 0, 0]);
        let path = dir.join(format!("{w}x{h}.png"));
        std::fs::write(&path, bytes).unwrap();
        path.to_string_lossy().into_owned()
    }

    #[test]
    fn a_portrait_picture_takes_the_text_width_at_its_own_shape() {
        let dir = tempfile::tempdir().unwrap();
        let cover = png(dir.path(), 300, 450);
        let mut body = Body::default();
        let mut top = 0.0;
        assert!(image(&mut body, &mut top, &cover, 280.0, 1000.0));
        assert_eq!((body.images[0].width, body.images[0].height), (280.0, 420.0));
        assert_eq!(body.height, 420.0);
    }

    #[test]
    fn a_wide_picture_takes_the_text_width() {
        let dir = tempfile::tempdir().unwrap();
        let photo = png(dir.path(), 400, 200);
        let mut body = Body::default();
        let mut top = 0.0;
        assert!(image(&mut body, &mut top, &photo, 280.0, 1000.0));
        assert_eq!((body.images[0].width, body.images[0].height), (280.0, 140.0));
    }

    #[test]
    fn a_picture_short_of_room_shrinks_whole_or_is_left_out() {
        let dir = tempfile::tempdir().unwrap();
        let cover = png(dir.path(), 300, 450);
        let mut body = Body::default();
        let mut top = 0.0;
        assert!(!image(&mut body, &mut top, &cover, 280.0, 120.0));
        assert_eq!((body.images[0].width, body.images[0].height), (80.0, 120.0));

        let mut none = Body::default();
        let mut top = 0.0;
        assert!(!image(&mut none, &mut top, &cover, 280.0, BODY_IMAGE_MIN_HEIGHT - 1.0));
        assert!(none.images.is_empty());
    }

    fn span(text: &str, marks: Marks) -> Span {
        Span { text: text.into(), marks }
    }

    fn bold() -> Marks {
        Marks { strong: true, ..Marks::default() }
    }

    fn block(kind: BlockKind, spans: Vec<Span>) -> Block {
        Block { kind, spans }
    }

    fn item(marker: Marker, depth: usize, text: &str) -> Block {
        block(BlockKind::Item { marker, depth }, vec![span(text, Marks::default())])
    }

    fn task(index: usize, checked: bool) -> Marker {
        Marker::Task { index, checked }
    }

    #[test]
    fn soft_breaks_become_spaces_and_bold_is_marked() {
        assert_eq!(
            parse("one\ntwo **three** four"),
            vec![block(
                BlockKind::Paragraph,
                vec![
                    span("one two ", Marks::default()),
                    span("three", bold()),
                    span(" four", Marks::default()),
                ],
            )]
        );
    }

    #[test]
    fn lists_carry_markers_and_nesting_depth() {
        assert_eq!(
            parse("- a\n  - b\n- c\n\n1. x\n2. y"),
            vec![
                item(Marker::Bullet, 0, "a"),
                item(Marker::Bullet, 1, "b"),
                item(Marker::Bullet, 0, "c"),
                item(Marker::Number(1), 0, "x"),
                item(Marker::Number(2), 0, "y"),
            ]
        );
    }

    #[test]
    fn task_items_are_numbered_in_document_order_across_nesting_and_list_kinds() {
        assert_eq!(
            parse("- [ ] a\n  - [x] b\n- plain\n- [ ] c\n\n1. [x] d\n2. e"),
            vec![
                item(task(0, false), 0, "a"),
                item(task(1, true), 1, "b"),
                item(Marker::Bullet, 0, "plain"),
                item(task(2, false), 0, "c"),
                item(task(3, true), 0, "d"),
                item(Marker::Number(2), 0, "e"),
            ]
        );
    }

    #[test]
    fn toggling_flips_only_the_nth_task_item() {
        let src = "Buy:\n\n- [ ] milk\n  - [x] oat\n- not a task [ ]\n\n1. [ ] bread\n2. [X] jam";
        let toggled = |n| toggle_task(src, n).unwrap();
        assert_eq!(toggled(0), src.replace("[ ] milk", "[x] milk"));
        assert_eq!(toggled(1), src.replace("[x] oat", "[ ] oat"));
        assert_eq!(toggled(2), src.replace("[ ] bread", "[x] bread"));
        assert_eq!(toggled(3), src.replace("[X] jam", "[ ] jam"));
        assert_eq!(toggle_task(src, 4), None);
        assert_eq!(toggle_task("no tasks here", 0), None);
    }

    #[test]
    fn toggling_finds_the_box_after_multibyte_text_and_inside_a_quote() {
        assert_eq!(
            toggle_task("café ☕\n\n> * [ ] añadir", 0).as_deref(),
            Some("café ☕\n\n> * [x] añadir")
        );
        assert_eq!(toggle_task("- [ ] a\n- [ ] b", 1).as_deref(), Some("- [ ] a\n- [x] b"));
    }

    #[test]
    fn progress_counts_done_and_total_task_items() {
        let label = |src| Progress::of(&parse(src)).map(Progress::label);
        assert_eq!(label("- [x] a\n- [ ] b\n  - [x] c\n- d"), Some("2/3".into()));
        assert_eq!(label("- a\n- b"), None);
    }

    #[test]
    fn a_fence_keeps_its_lines_and_language_and_inline_code_is_marked() {
        let code = Marks { code: true, ..Marks::default() };
        assert_eq!(
            parse("# Title\n\nuse `x` here\n\n```rust\nlet a = 1;\n\n  let b = 2;\n```"),
            vec![
                block(BlockKind::Heading, vec![span("Title", Marks::default())]),
                block(
                    BlockKind::Paragraph,
                    vec![
                        span("use ", Marks::default()),
                        span("x", code),
                        span(" here", Marks::default()),
                    ],
                ),
                block(
                    BlockKind::Code {
                        lang: Some("rust".into()),
                        lines: vec!["let a = 1;".into(), "".into(), "  let b = 2;".into()],
                    },
                    vec![],
                ),
            ]
        );
    }

    #[test]
    fn links_are_marked_and_empty_input_has_no_blocks() {
        let link = Marks { link: true, ..Marks::default() };
        assert_eq!(
            parse("[docs](https://x.dev)"),
            vec![block(BlockKind::Paragraph, vec![span("docs", link)])]
        );
        assert_eq!(parse(""), vec![]);
    }

    #[test]
    fn wiki_links_show_their_title_or_alias_as_a_link() {
        let link = Marks { link: true, ..Marks::default() };
        assert_eq!(
            parse("See [[Rust]] and [[GPUI|the ui]]."),
            vec![block(
                BlockKind::Paragraph,
                vec![span("See ", Marks::default()), span("Rust", link), span(" and ", Marks::default()), span("the ui", link), span(".", Marks::default())]
            )]
        );
        assert_eq!(parse("[[ ]] stays"), vec![block(BlockKind::Paragraph, vec![span("[[ ]] stays", Marks::default())])]);
    }

    #[test]
    fn boundaries_split_text_and_drop_the_spaces_at_the_seams() {
        let text = "hello brave new world";
        let (ranges, clamped) = split_ranges(text, &[6, 12], None);
        let lines: Vec<&str> = ranges.into_iter().map(|r| &text[r]).collect();
        assert_eq!(lines, ["hello", "brave", "new world"]);
        assert!(!clamped);
    }

    #[test]
    fn the_last_allowed_line_takes_all_the_remaining_text() {
        let text = "hello brave new world ";
        let (ranges, clamped) = split_ranges(text, &[6, 12], Some(2));
        let lines: Vec<&str> = ranges.into_iter().map(|r| &text[r]).collect();
        assert_eq!(lines, ["hello", "brave new world"]);
        assert!(clamped);
    }

    #[test]
    fn a_first_line_keeps_its_indentation() {
        let text = "  let x";
        let (ranges, _) = split_ranges(text, &[], None);
        assert_eq!(ranges, vec![0..7]);
    }

    #[test]
    fn runs_are_cut_to_the_line_range() {
        let runs = [(6, Marks::default()), (5, bold()), (4, Marks::default())];
        assert_eq!(slice_runs(&runs, 3..8), vec![(3, Marks::default()), (2, bold())]);
        assert_eq!(slice_runs(&runs, 6..11), vec![(5, bold())]);
    }
}
