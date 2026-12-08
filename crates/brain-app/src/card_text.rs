//! Card text laid out once, in world units at zoom 1.
//!
//! Wrapping text freshly at every zoom level moves line breaks, because the
//! system font's tracking changes with point size. Here the breaks are decided
//! at the reference size; the card then paints each visual line without
//! wrapping at the zoomed size, so zooming only scales glyphs. Card heights
//! come from the same layout and are zoom-independent too.

use crate::style::{self, TextStyle, space, text, weight};
use gpui::{FontStyle, FontWeight, SharedString, TextRun, Window, black, font, px};
use markdown::{ParseOptions, mdast::Node, to_mdast};
use std::ops::Range;

const TITLE_LINES: usize = 3;
pub const MAX_NOTE_HEIGHT: f32 = 480.0;
const LINK_BODY_LINES: f32 = 6.0;
/// The Open/Retry button row of a link footer.
const HOST_ROW_HEIGHT: f32 = 54.0;
/// A node touching this many edges is a hub.
const HUB_EDGES: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Prominence {
    Hub,
    Leaf,
}

impl Prominence {
    pub fn from_edge_count(edges: usize) -> Self {
        if edges >= HUB_EDGES { Self::Hub } else { Self::Leaf }
    }

    /// Hubs read heavier and larger.
    pub fn title(self) -> (TextStyle, FontWeight) {
        match self {
            Self::Leaf => (text::M, weight::MEDIUM),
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

#[derive(Clone, Debug, PartialEq)]
pub enum BlockKind {
    Paragraph,
    Heading,
    Item { marker: String, depth: usize },
    Code,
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
    blocks(&root, 0, &mut out);
    out
}

fn plain(text: String) -> Span {
    Span { text, marks: Marks::default() }
}

fn blocks(node: &Node, depth: usize, out: &mut Vec<Block>) {
    match node {
        Node::Root(_) | Node::Blockquote(_) => {
            node.children().into_iter().flatten().for_each(|child| blocks(child, depth, out));
        }
        Node::Paragraph(_) => out.push(Block { kind: BlockKind::Paragraph, spans: inlines(node) }),
        Node::Heading(_) => out.push(Block { kind: BlockKind::Heading, spans: inlines(node) }),
        Node::List(list) => {
            let first = list.start.unwrap_or(1);
            for (i, item) in list.children.iter().enumerate() {
                let marker =
                    if list.ordered { format!("{}.", first + i as u32) } else { "•".into() };
                item_blocks(item, marker, depth, out);
            }
        }
        Node::Code(code) => {
            for line in code.value.lines() {
                let marks = Marks { code: true, ..Marks::default() };
                let spans = if line.is_empty() {
                    vec![]
                } else {
                    vec![Span { text: line.to_owned(), marks }]
                };
                out.push(Block { kind: BlockKind::Code, spans });
            }
        }
        Node::ThematicBreak(_) | Node::Definition(_) => {}
        _ => {
            let spans = inlines(node);
            if !spans.is_empty() {
                out.push(Block { kind: BlockKind::Paragraph, spans });
            }
        }
    }
}

fn item_blocks(item: &Node, marker: String, depth: usize, out: &mut Vec<Block>) {
    let mut marker = Some(marker);
    for child in item.children().into_iter().flatten() {
        match child {
            Node::List(_) => blocks(child, depth + 1, out),
            Node::Paragraph(_) => out.push(Block {
                kind: BlockKind::Item { marker: marker.take().unwrap_or_default(), depth },
                spans: inlines(child),
            }),
            other => blocks(other, depth, out),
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
        Node::Text(t) => push(&t.value, marks),
        Node::InlineCode(t) => push(&t.value, Marks { code: true, ..marks }),
        Node::Break(_) => push(" ", marks),
        Node::Html(t) => push(&t.value, marks),
        Node::Strong(_) => recurse(node, Marks { strong: true, ..marks }, out),
        Node::Emphasis(_) => recurse(node, Marks { emphasis: true, ..marks }, out),
        Node::Link(_) => recurse(node, Marks { link: true, ..marks }, out),
        _ => recurse(node, marks, out),
    }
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
    pub marker: Option<SharedString>,
}

#[derive(Clone, Debug, Default)]
pub struct Title {
    pub lines: Vec<Line>,
    /// The last line then holds all the remaining text, to be ellipsized.
    pub clamped: bool,
    pub height: f32,
}

#[derive(Clone, Debug)]
pub struct BodyLine {
    pub line: Line,
    pub top: f32,
}

#[derive(Clone, Debug, Default)]
pub struct Body {
    pub lines: Vec<BodyLine>,
    /// Lines that did not fit were dropped.
    pub clipped: bool,
    pub height: f32,
}

#[derive(Clone, Debug)]
pub struct CardLayout {
    pub title: Title,
    pub body: Body,
    /// What the card needs, in world units. Zoom does not change it.
    pub height: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CardKind {
    Note,
    Link,
}

/// What a layout depends on; unchanged means the cached layout still holds.
#[derive(Clone, Debug, PartialEq)]
pub struct LayoutKey {
    pub title: String,
    pub body: String,
    pub width: f32,
    pub kind: CardKind,
    pub prominence: Prominence,
}

pub fn layout(key: &LayoutKey, window: &Window) -> CardLayout {
    let content = (key.width - 2.0 * space::M).max(1.0);
    let measure = Measure { window };
    let (style, base) = key.prominence.title();
    let title = measure.title(&key.title, content, style, base, TITLE_LINES);

    let max_body = match key.kind {
        CardKind::Note => MAX_NOTE_HEIGHT - 2.0 * space::M - title.height - space::XS,
        CardKind::Link => LINK_BODY_LINES * text::S.line,
    };
    let body = measure.body(&key.body, content, max_body);
    let with_body = if body.lines.is_empty() { 0.0 } else { space::XS + body.height };
    let text_height = space::M + title.height + with_body + space::M;
    let height = match key.kind {
        CardKind::Note => text_height,
        CardKind::Link => {
            let host = HOST_ROW_HEIGHT + space::M;
            key.width / 2.0 + space::XXS + text_height + host
        }
    };
    CardLayout { title, body, height }
}

struct Measure<'a> {
    window: &'a Window,
}

impl Measure<'_> {
    fn title(
        &self,
        title: &str,
        width: f32,
        style: TextStyle,
        base: FontWeight,
        max_lines: usize,
    ) -> Title {
        let spans = [plain(title.replace('\n', " "))];
        let (lines, clamped) = self.wrap(&spans, width, style, base, Some(max_lines));
        let height = lines.len() as f32 * style.line;
        Title { lines, clamped, height }
    }

    fn body(&self, src: &str, width: f32, max_height: f32) -> Body {
        let mut body = Body::default();
        let mut top = 0.0;
        for (i, block) in parse(src).iter().enumerate() {
            if i > 0 {
                top += space::XS;
            }
            let (indent, marker) = match &block.kind {
                BlockKind::Item { marker, depth } => {
                    (space::S * (*depth + 1) as f32, Some(SharedString::from(marker.clone())))
                }
                _ => (0.0, None),
            };
            let base = if block.kind == BlockKind::Heading { weight::MEDIUM } else { weight::REGULAR };
            let (lines, _) = self.wrap(&block.spans, width - indent, text::S, base, None);
            for (n, mut line) in lines.into_iter().enumerate() {
                if top + text::S.line > max_height {
                    body.clipped = true;
                    body.height = body.lines.last().map_or(0.0, |l| l.top + text::S.line);
                    return body;
                }
                line.indent = indent;
                line.marker = if n == 0 { marker.clone() } else { None };
                body.lines.push(BodyLine { line, top });
                top += text::S.line;
            }
        }
        body.height = body.lines.last().map_or(0.0, |l| l.top + text::S.line);
        body
    }

    /// Shapes `spans` at `style.size` and breaks them to `width`.
    fn wrap(
        &self,
        spans: &[Span],
        width: f32,
        style: TextStyle,
        base: FontWeight,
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
                    font: face(&s.marks, base),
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

fn face(marks: &Marks, base: FontWeight) -> gpui::Font {
    let mut f = font(style::family());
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

    fn span(text: &str, marks: Marks) -> Span {
        Span { text: text.into(), marks }
    }

    fn bold() -> Marks {
        Marks { strong: true, ..Marks::default() }
    }

    fn block(kind: BlockKind, spans: Vec<Span>) -> Block {
        Block { kind, spans }
    }

    fn item(marker: &str, depth: usize, text: &str) -> Block {
        block(BlockKind::Item { marker: marker.into(), depth }, vec![span(text, Marks::default())])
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
                item("•", 0, "a"),
                item("•", 1, "b"),
                item("•", 0, "c"),
                item("1.", 0, "x"),
                item("2.", 0, "y"),
            ]
        );
    }

    #[test]
    fn code_blocks_split_per_line_and_inline_code_is_marked() {
        let code = Marks { code: true, ..Marks::default() };
        assert_eq!(
            parse("# Title\n\nuse `x` here\n\n```\nlet a = 1;\n\nlet b = 2;\n```"),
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
                block(BlockKind::Code, vec![span("let a = 1;", code)]),
                block(BlockKind::Code, vec![]),
                block(BlockKind::Code, vec![span("let b = 2;", code)]),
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
