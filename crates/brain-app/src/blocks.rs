//! A note body as a list of blocks, and the rules for editing it.
//!
//! Storage stays markdown: `Doc::parse` reads it and `Doc::to_markdown` writes
//! it back. Markdown the editor does not model is kept as `Kind::Raw`, its
//! source slice untouched, so opening and saving a note never loses text.

use markdown::{
    ParseOptions,
    mdast::{List, Node},
    to_mdast,
};
use std::ops::Range;
use crate::style;

pub type BlockId = u64;

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Paragraph,
    /// Levels 1 to 3.
    Heading(u8),
    Bullet,
    /// Its number comes from its place in the list.
    Numbered,
    Task {
        checked: bool,
    },
    Code {
        lang: String,
    },
    /// A picture on a line of its own. Its text is the picture's absolute path.
    Image {
        alt: String,
    },
    /// Markdown the editor does not model (tables, quotes, html, complex
    /// lists). Its text is the exact source and is written back verbatim.
    Raw,
}

impl Kind {
    pub fn is_list(&self) -> bool {
        matches!(self, Kind::Bullet | Kind::Numbered | Kind::Task { .. })
    }

    /// Edited as text. An image is edited by moving or removing it.
    pub fn is_text(&self) -> bool {
        !matches!(self, Kind::Image { .. })
    }

    /// Text that is source, not prose: Enter and Tab type into it.
    fn is_verbatim(&self) -> bool {
        matches!(self, Kind::Code { .. } | Kind::Raw)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub id: BlockId,
    pub kind: Kind,
    /// Nesting of a list item; 0 for every other kind.
    pub depth: usize,
    /// Inline markdown source without the block's prefix.
    pub text: String,
}

/// Where a block sits once its neighbors are taken into account.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Row {
    /// A list item nests at most one level under the item before it.
    pub depth: usize,
    pub number: Option<usize>,
}

/// A selection inside one block, in bytes of its text. An empty range is a cursor.
#[derive(Clone, Debug, PartialEq)]
pub struct Caret {
    pub block: BlockId,
    pub range: Range<usize>,
}

impl Caret {
    pub fn at(block: BlockId, offset: usize) -> Self {
        Self { block, range: offset..offset }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    Enter,
    ShiftEnter,
    Backspace,
    Delete,
    Indent,
    Outdent,
    /// The block's text was just edited; turns a typed markdown prefix into its kind.
    TextChanged,
}

/// Where a moved block lands, relative to a row that stays put.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    Before(BlockId),
    /// Right under the row: ahead of its nested items when it has any.
    After(BlockId),
}

/// Never empty: a blank document is one empty paragraph.
#[derive(Clone, Debug)]
pub struct Doc {
    pub blocks: Vec<Block>,
    next_id: BlockId,
}

impl Doc {
    pub fn parse(md: &str) -> Doc {
        let mut doc = Doc { blocks: Vec::new(), next_id: 1 };
        let root = to_mdast(md, &ParseOptions::gfm()).ok();
        // Start of the run of unmodeled nodes the last block covers, so that
        // neighbors (two link definitions, a quote and its table) stay one slice.
        let mut raw_from = None;
        for node in root.iter().flat_map(|root| root.children().into_iter().flatten()) {
            if let Some(blocks) = modeled(node, md) {
                raw_from = None;
                for (kind, depth, text) in blocks {
                    doc.push(kind, depth, text);
                }
                continue;
            }
            let Some(at) = node.position() else { continue };
            match raw_from {
                Some(from) => {
                    let last = doc.blocks.last_mut().expect("a raw run has a block");
                    last.text = md[from..at.end.offset].to_owned();
                }
                None => {
                    raw_from = Some(at.start.offset);
                    doc.push(Kind::Raw, 0, md[at.start.offset..at.end.offset].to_owned());
                }
            }
        }
        doc.settle();
        doc
    }

    /// Keeps a block to type in at the end: a doc is never empty, and the
    /// caret can always go below a picture.
    fn settle(&mut self) {
        if self.blocks.last().is_none_or(|last| !last.kind.is_text()) {
            self.push(Kind::Paragraph, 0, String::new());
        }
    }

    /// Blocks with no text are dropped, except code.
    pub fn to_markdown(&self) -> String {
        let kept: Vec<&Block> = self
            .blocks
            .iter()
            .filter(|b| matches!(b.kind, Kind::Code { .. }) || !b.text.trim().is_empty())
            .collect();
        let rows = rows(kept.iter().copied());
        let mut out = String::new();
        // Width of the marker of the open item at each depth: a nested item
        // is indented to where its parent's text starts.
        let mut widths: Vec<usize> = Vec::new();
        let mut after_list = false;
        for (block, row) in kept.iter().zip(rows) {
            let list = block.kind.is_list();
            if !out.is_empty() {
                out.push_str(if list && after_list { "\n" } else { "\n\n" });
            }
            after_list = list;
            match &block.kind {
                Kind::Paragraph => out.push_str(&prose(&block.text, "")),
                Kind::Heading(level) => {
                    out.push_str(&"#".repeat(usize::from(*level)));
                    out.push(' ');
                    out.push_str(&block.text.replace('\n', " "));
                }
                Kind::Bullet | Kind::Numbered | Kind::Task { .. } => {
                    widths.truncate(row.depth);
                    let indent = " ".repeat(widths.iter().sum());
                    let marker = match row.number {
                        Some(n) => format!("{n}. "),
                        None => "- ".to_owned(),
                    };
                    let hang = format!("{indent}{}", " ".repeat(marker.len()));
                    out.push_str(&indent);
                    out.push_str(&marker);
                    match block.kind {
                        Kind::Task { checked: true } => out.push_str("[x] "),
                        Kind::Task { checked: false } => out.push_str("[ ] "),
                        _ => {}
                    }
                    out.push_str(&prose(&block.text, &hang));
                    widths.push(marker.len());
                }
                Kind::Code { lang } => {
                    let fence = "`".repeat(longest_backtick_run(&block.text).max(2) + 1);
                    out.push_str(&fence);
                    out.push_str(lang);
                    out.push('\n');
                    if !block.text.is_empty() {
                        out.push_str(&block.text);
                        out.push('\n');
                    }
                    out.push_str(&fence);
                }
                Kind::Image { alt } => {
                    let alt = alt.replace('\\', "\\\\").replace('[', "\\[").replace(']', "\\]");
                    out.push_str(&format!("![{alt}](<{}>)", block.text));
                }
                Kind::Raw => out.push_str(&block.text),
            }
            if !list {
                widths.clear();
            }
        }
        out
    }

    /// Where each block sits: its effective depth and, for a numbered item, its number.
    pub fn rows(&self) -> Vec<Row> {
        rows(&self.blocks)
    }

    /// Runs `cmd` at `at`. `None` means the rules have nothing to say and the
    /// text input should handle the key itself.
    pub fn apply(&mut self, at: Caret, cmd: Command) -> Option<Caret> {
        let ix = self.index(at.block)?;
        let id = at.block;
        let len = self.blocks[ix].text.len();
        let end = at.range.end.min(len);
        let start = at.range.start.min(end);
        let text = &self.blocks[ix].text;
        if !text.is_char_boundary(start) || !text.is_char_boundary(end) {
            return None;
        }
        let cursor = start == end;
        let kind = self.blocks[ix].kind.clone();
        match cmd {
            Command::Enter | Command::ShiftEnter => {
                if kind.is_verbatim() {
                    let leaves = cmd == Command::Enter && cursor && end == len && text.ends_with('\n');
                    if !leaves {
                        return None;
                    }
                    self.blocks[ix].text.pop();
                    return Some(self.insert(ix + 1, Kind::Paragraph, 0, String::new()));
                }
                if kind == Kind::Paragraph {
                    if cmd == Command::ShiftEnter {
                        return None;
                    }
                    if let Some((code @ Kind::Code { .. }, _)) = shortcut(text) {
                        self.blocks[ix].kind = code;
                        self.blocks[ix].text.clear();
                        return Some(Caret::at(id, 0));
                    }
                }
                let block = &mut self.blocks[ix];
                if kind.is_list() && block.text.is_empty() {
                    if block.depth > 0 {
                        block.depth -= 1;
                    } else {
                        block.kind = Kind::Paragraph;
                    }
                    return Some(Caret::at(id, 0));
                }
                let (next, depth) = match kind {
                    Kind::Task { .. } => (Kind::Task { checked: false }, block.depth),
                    Kind::Bullet | Kind::Numbered => (kind, block.depth),
                    _ => (Kind::Paragraph, 0),
                };
                let tail = block.text.split_off(end);
                block.text.truncate(start);
                if start == 0 && !tail.is_empty() {
                    // The block keeps its kind and its text; the empty one goes above.
                    block.text = tail;
                    self.insert(ix, next, depth, String::new());
                    return Some(Caret::at(id, 0));
                }
                Some(self.insert(ix + 1, next, depth, tail))
            }
            Command::Backspace => {
                if !cursor || start != 0 {
                    return None;
                }
                if kind != Kind::Paragraph {
                    self.blocks[ix].kind = Kind::Paragraph;
                    self.blocks[ix].depth = 0;
                } else if ix > 0 && !self.blocks[ix - 1].kind.is_text() {
                    // A picture is not joined into text. An empty line under
                    // it goes, and the caret to the text above the picture.
                    if !self.blocks[ix].text.is_empty() || ix + 1 == self.blocks.len() {
                        return Some(Caret::at(id, 0));
                    }
                    self.blocks.remove(ix);
                    let above = (0..ix).rev().find(|at| self.blocks[*at].kind.is_text());
                    let to = above.unwrap_or(ix);
                    let block = &self.blocks[to];
                    return Some(Caret::at(block.id, if above.is_some() { block.text.len() } else { 0 }));
                } else if ix > 0 {
                    let block = self.blocks.remove(ix);
                    let above = &mut self.blocks[ix - 1];
                    let joint = above.text.len();
                    above.text.push_str(&block.text);
                    return Some(Caret::at(above.id, joint));
                }
                Some(Caret::at(id, 0))
            }
            Command::Delete => {
                if !cursor || end != len || ix + 1 == self.blocks.len() {
                    return None;
                }
                if !self.blocks[ix + 1].kind.is_text() {
                    return Some(Caret::at(id, end));
                }
                let below = self.blocks.remove(ix + 1);
                self.blocks[ix].text.push_str(&below.text);
                Some(Caret::at(id, end))
            }
            Command::Indent | Command::Outdent => {
                if kind.is_verbatim() {
                    return None;
                }
                if kind.is_list() {
                    let deepest = match ix.checked_sub(1).map(|above| &self.blocks[above]) {
                        Some(above) if above.kind.is_list() => above.depth + 1,
                        _ => 0,
                    };
                    let block = &mut self.blocks[ix];
                    block.depth = match cmd {
                        Command::Indent => (block.depth + 1).min(deepest),
                        _ => block.depth.saturating_sub(1),
                    };
                }
                Some(Caret { block: id, range: start..end })
            }
            Command::TextChanged => {
                let (next, prefix) = match kind {
                    Kind::Paragraph => shortcut(text).filter(|(kind, _)| !kind.is_verbatim())?,
                    Kind::Bullet => {
                        shortcut(text).filter(|(kind, _)| matches!(kind, Kind::Task { .. }))?
                    }
                    _ => return None,
                };
                let block = &mut self.blocks[ix];
                block.kind = next;
                block.text.drain(..prefix);
                Some(Caret {
                    block: id,
                    range: start.saturating_sub(prefix)..end.saturating_sub(prefix),
                })
            }
        }
    }

    pub fn set_text(&mut self, id: BlockId, text: &str) {
        if let Some(block) = self.block_mut(id) {
            block.text = text.to_owned();
        }
    }

    pub fn set_kind(&mut self, id: BlockId, kind: Kind) {
        if let Some(block) = self.block_mut(id) {
            if !kind.is_list() {
                block.depth = 0;
            }
            block.kind = kind;
        }
    }

    pub fn toggle_task(&mut self, id: BlockId) {
        if let Some(Block { kind: Kind::Task { checked }, .. }) = self.block_mut(id) {
            *checked = !*checked;
        }
    }

    /// Enter in a title kept above the body: `tail`, the title's text after
    /// the caret, starts the body. With nothing to carry, an empty first block
    /// is reused.
    pub fn open_first(&mut self, tail: String) -> Caret {
        if tail.is_empty() && self.blocks[0].text.is_empty() {
            return Caret::at(self.blocks[0].id, 0);
        }
        self.insert(0, Kind::Paragraph, 0, tail)
    }

    /// Backspace at the start of the body, under a title: takes the first
    /// paragraph's text out to be joined to the title. `None` when the body
    /// starts with another kind of block.
    pub fn take_first(&mut self) -> Option<String> {
        if self.blocks[0].kind != Kind::Paragraph {
            return None;
        }
        if self.blocks.len() == 1 {
            return Some(std::mem::take(&mut self.blocks[0].text));
        }
        Some(self.blocks.remove(0).text)
    }

    /// Puts pictures, by absolute path, under block `at`; an empty paragraph
    /// there gives its place to them. Returns a cursor in the text block that
    /// follows them, made if there is none.
    pub fn insert_images(&mut self, at: BlockId, paths: &[String]) -> Option<Caret> {
        let mut ix = self.index(at)?;
        if paths.is_empty() {
            return None;
        }
        let block = &self.blocks[ix];
        if block.kind == Kind::Paragraph && block.text.is_empty() {
            self.blocks.remove(ix);
        } else {
            ix += 1;
        }
        for path in paths {
            self.insert(ix, Kind::Image { alt: String::new() }, 0, path.clone());
            ix += 1;
        }
        Some(match self.blocks.get(ix) {
            Some(next) if next.kind.is_text() => Caret::at(next.id, 0),
            _ => self.insert(ix, Kind::Paragraph, 0, String::new()),
        })
    }

    /// Takes a block out on its own; what was nested under it stays.
    pub fn remove(&mut self, id: BlockId) {
        if let Some(ix) = self.index(id) {
            self.blocks.remove(ix);
            self.settle();
        }
    }

    /// The block and the items nested under it.
    pub fn subtree(&self, id: BlockId) -> Option<Range<usize>> {
        let ix = self.index(id)?;
        Some(ix..subtree_end(&self.depths(), ix))
    }

    /// Moves `id` and what is nested under it to `place`, at the depth of the
    /// row it lands beside. `false`, and no change, when `place` is inside
    /// what is moved or is where it already sits.
    pub fn move_block(&mut self, id: BlockId, place: Place) -> bool {
        let Some((moved, to, depth)) = self.landing(id, place) else { return false };
        self.relocate(moved, to, depth);
        self.settle();
        true
    }

    /// Whether `move_block` would move anything.
    pub fn accepts(&self, id: BlockId, place: Place) -> bool {
        self.landing(id, place).is_some()
    }

    /// Swaps `id` and its nested items with the sibling above. A first child
    /// has none and goes above its parent, at the parent's depth.
    pub fn move_up(&mut self, id: BlockId) -> bool {
        let depths = self.depths();
        let Some(from) = self.index(id) else { return false };
        let Some(over) = (0..from).rev().find(|at| depths[*at] <= depths[from]) else { return false };
        self.relocate(from..subtree_end(&depths, from), over, depths[over]);
        self.settle();
        true
    }

    /// Swaps `id` and its nested items with the sibling below. A last child
    /// has none and goes below the next row and its nested items, at that
    /// row's depth.
    pub fn move_down(&mut self, id: BlockId) -> bool {
        let depths = self.depths();
        let Some(from) = self.index(id) else { return false };
        let moved = from..subtree_end(&depths, from);
        let Some(&depth) = depths.get(moved.end) else { return false };
        self.relocate(moved.clone(), subtree_end(&depths, moved.end), depth);
        self.settle();
        true
    }

    /// What `place` asks for: the rows to lift, the index they go to (counted
    /// before lifting) and the depth of the first.
    fn landing(&self, id: BlockId, place: Place) -> Option<(Range<usize>, usize, usize)> {
        let depths = self.depths();
        let moved = self.subtree(id)?;
        let (beside, to, depth) = match place {
            Place::Before(target) => {
                let at = self.index(target)?;
                (at, at, depths[at])
            }
            Place::After(target) => {
                let at = self.index(target)?;
                let child = depths.get(at + 1).copied().filter(|below| *below > depths[at]);
                (at, at + 1, child.unwrap_or(depths[at]))
            }
        };
        if moved.contains(&beside) || to == moved.start || to == moved.end {
            return None;
        }
        let depth = if self.blocks[moved.start].kind.is_list() { depth } else { 0 };
        Some((moved, to, depth))
    }

    fn relocate(&mut self, moved: Range<usize>, to: usize, depth: usize) {
        // Stored depths may be deeper than the rows are drawn. Settling them
        // first keeps every other row where the user sees it.
        let depths = self.depths();
        for (block, depth) in self.blocks.iter_mut().zip(depths) {
            block.depth = depth;
        }
        let root = self.blocks[moved.start].depth;
        let to = if to > moved.start { to - moved.len() } else { to };
        let mut lifted: Vec<Block> = self.blocks.drain(moved).collect();
        for block in &mut lifted {
            block.depth = block.depth - root + depth;
        }
        self.blocks.splice(to..to, lifted);
    }

    fn depths(&self) -> Vec<usize> {
        self.rows().iter().map(|row| row.depth).collect()
    }

    pub fn index(&self, id: BlockId) -> Option<usize> {
        self.blocks.iter().position(|b| b.id == id)
    }

    pub fn block(&self, id: BlockId) -> Option<&Block> {
        self.blocks.iter().find(|b| b.id == id)
    }

    fn block_mut(&mut self, id: BlockId) -> Option<&mut Block> {
        self.blocks.iter_mut().find(|b| b.id == id)
    }

    fn push(&mut self, kind: Kind, depth: usize, text: String) {
        self.insert(self.blocks.len(), kind, depth, text);
    }

    /// Returns a cursor at the start of the new block.
    fn insert(&mut self, ix: usize, kind: Kind, depth: usize, text: String) -> Caret {
        let id = self.next_id;
        self.next_id += 1;
        self.blocks.insert(ix, Block { id, kind, depth, text });
        Caret::at(id, 0)
    }
}

fn rows<'a>(blocks: impl IntoIterator<Item = &'a Block>) -> Vec<Row> {
    // Numbered items seen so far at each depth of the list being walked.
    let mut counts: Vec<usize> = Vec::new();
    blocks
        .into_iter()
        .map(|block| {
            if !block.kind.is_list() {
                counts.clear();
                return Row { depth: 0, number: None };
            }
            let depth = block.depth.min(counts.len());
            counts.resize(depth + 1, 0);
            let number = (block.kind == Kind::Numbered).then(|| counts[depth] + 1);
            counts[depth] = number.unwrap_or(0);
            Row { depth, number }
        })
        .collect()
}

/// Where the rows nested under row `ix` end.
fn subtree_end(depths: &[usize], ix: usize) -> usize {
    (ix + 1..depths.len()).find(|at| depths[*at] <= depths[ix]).unwrap_or(depths.len())
}

/// The blocks a top-level node becomes, or `None` if it has to stay raw.
fn modeled(node: &Node, md: &str) -> Option<Vec<(Kind, usize, String)>> {
    match node {
        Node::Paragraph(paragraph) => match paragraph.children.as_slice() {
            // Only a picture on disk is drawn; one on the web stays text.
            [Node::Image(image)] if image.url.starts_with('/') && !image.url.contains('>') => {
                Some(vec![(Kind::Image { alt: image.alt.clone() }, 0, image.url.clone())])
            }
            _ => Some(vec![(Kind::Paragraph, 0, unescaped(source(node, md)?))]),
        },
        Node::Heading(heading) if heading.depth <= 3 && source(node, md)?.starts_with('#') => {
            let text = match (heading.children.first(), heading.children.last()) {
                (Some(first), Some(last)) => {
                    md[first.position()?.start.offset..last.position()?.end.offset].to_owned()
                }
                _ => String::new(),
            };
            Some(vec![(Kind::Heading(heading.depth), 0, text)])
        }
        Node::Code(code) => {
            let lang = [code.lang.as_deref(), code.meta.as_deref()]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" ");
            Some(vec![(Kind::Code { lang }, 0, code.value.clone())])
        }
        Node::List(list) => {
            let mut out = Vec::new();
            items(list, 0, md, &mut out)?;
            Some(out)
        }
        _ => None,
    }
}

/// A list is modeled when every item is one paragraph, then nested lists.
fn items(list: &List, depth: usize, md: &str, out: &mut Vec<(Kind, usize, String)>) -> Option<()> {
    // Numbers are derived from position, so a list starting elsewhere would be renumbered.
    if list.ordered && list.start != Some(1) {
        return None;
    }
    for item in &list.children {
        let Node::ListItem(item) = item else { return None };
        let kind = match item.checked {
            Some(checked) => Kind::Task { checked },
            None if list.ordered => Kind::Numbered,
            None => Kind::Bullet,
        };
        let mut children = item.children.iter();
        let text = match children.next() {
            None => String::new(),
            Some(paragraph @ Node::Paragraph(_)) => unescaped(source(paragraph, md)?),
            Some(_) => return None,
        };
        out.push((kind, depth, text));
        for nested in children {
            let Node::List(nested) = nested else { return None };
            items(nested, depth + 1, md, out)?;
        }
    }
    Some(())
}

fn source<'a>(node: &Node, md: &'a str) -> Option<&'a str> {
    let at = node.position()?;
    md.get(at.start.offset..at.end.offset)
}

/// Prose as markdown lines: indentation dropped (it would read as code), block
/// syntax escaped, and lines after the first hung under `hang`.
fn prose(text: &str, hang: &str) -> String {
    text.lines()
        .map(str::trim_start)
        // A blank line would end the paragraph, and inside a list item start a second one.
        .filter(|line| !line.is_empty())
        .map(|line| match block_marker(line) {
            Some(at) => format!("{}\\{}", &line[..at], &line[at..]),
            None => line.to_owned(),
        })
        .collect::<Vec<_>>()
        .join(&format!("\n{hang}"))
}

/// The inverse of `prose`.
fn unescaped(text: &str) -> String {
    text.lines()
        .map(str::trim_start)
        .map(|line| {
            let digits = line.bytes().take_while(u8::is_ascii_digit).count();
            if let Some(rest) = line[digits..].strip_prefix('\\') {
                let plain = format!("{}{rest}", &line[..digits]);
                if block_marker(&plain) == Some(digits) {
                    return plain;
                }
            }
            line.to_owned()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Where a backslash keeps `line` from being read as the start of a block, if
/// it would be: a heading, list item, quote, fence, rule or setext underline.
fn block_marker(line: &str) -> Option<usize> {
    let ends = |rest: &str| rest.is_empty() || rest.starts_with([' ', '\t']);
    let hashes = line.bytes().take_while(|b| *b == b'#').count();
    if (1..=6).contains(&hashes) && ends(&line[hashes..]) {
        return Some(0);
    }
    if line.starts_with(['-', '*', '+']) && ends(&line[1..]) {
        return Some(0);
    }
    if line.starts_with('>') || line.starts_with("```") || line.starts_with("~~~") {
        return Some(0);
    }
    let squeezed: String = line.chars().filter(|c| !c.is_whitespace()).collect();
    let all = |mark: char| squeezed.chars().all(|c| c == mark);
    if (squeezed.len() >= 3 && (all('-') || all('*') || all('_'))) || (!squeezed.is_empty() && all('=')) {
        return Some(0);
    }
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    let numbered = (1..=9).contains(&digits)
        && line[digits..].starts_with(['.', ')'])
        && ends(&line[digits + 1..]);
    numbered.then_some(digits)
}

fn longest_backtick_run(text: &str) -> usize {
    text.split(|c| c != '`').map(str::len).max().unwrap_or(0)
}

const PREFIXES: [(&str, Kind); 13] = [
    ("# ", Kind::Heading(1)),
    ("## ", Kind::Heading(2)),
    ("### ", Kind::Heading(3)),
    ("- [ ] ", Kind::Task { checked: false }),
    ("- [x] ", Kind::Task { checked: true }),
    ("- ", Kind::Bullet),
    ("* ", Kind::Bullet),
    ("+ ", Kind::Bullet),
    ("1. ", Kind::Numbered),
    ("[] ", Kind::Task { checked: false }),
    ("[ ] ", Kind::Task { checked: false }),
    ("[x] ", Kind::Task { checked: true }),
    ("[X] ", Kind::Task { checked: true }),
];

/// The kind a typed markdown prefix stands for, and how many bytes of `text`
/// the prefix takes. A fence is the whole text: "```rust".
pub fn shortcut(text: &str) -> Option<(Kind, usize)> {
    if let Some(lang) = text.strip_prefix("```") {
        let lang = lang.trim();
        let plain = !lang.contains(['`', ' ', '\n']);
        return plain.then(|| (Kind::Code { lang: lang.to_owned() }, text.len()));
    }
    PREFIXES
        .iter()
        .find(|(prefix, _)| text.starts_with(prefix))
        .map(|(prefix, kind)| (kind.clone(), prefix.len()))
}

pub struct SlashItem {
    pub label: &'static str,
    /// The heading the menu lists it under.
    pub group: &'static str,
    pub icon: &'static str,
    /// The markdown that types the same block.
    pub hint: &'static str,
    pub turn: Turn,
}

/// What picking a "/" item does to its block.
#[derive(Clone, Copy)]
pub enum Turn {
    Into(fn() -> Kind),
    /// Starts a `[[` link where the command was and offers the notes to link.
    Link,
}

pub const SLASH_ITEMS: &[SlashItem] = &[
    SlashItem { label: "Text", group: "Basic", icon: style::ICON_TEXT_T, hint: "", turn: Turn::Into(|| Kind::Paragraph) },
    SlashItem { label: "Heading 1", group: "Basic", icon: style::ICON_TEXT_H_ONE, hint: "#", turn: Turn::Into(|| Kind::Heading(1)) },
    SlashItem { label: "Heading 2", group: "Basic", icon: style::ICON_TEXT_H_TWO, hint: "##", turn: Turn::Into(|| Kind::Heading(2)) },
    SlashItem { label: "Heading 3", group: "Basic", icon: style::ICON_TEXT_H_THREE, hint: "###", turn: Turn::Into(|| Kind::Heading(3)) },
    SlashItem { label: "Bulleted list", group: "Lists", icon: style::ICON_LIST_BULLETS, hint: "-", turn: Turn::Into(|| Kind::Bullet) },
    SlashItem { label: "Numbered list", group: "Lists", icon: style::ICON_LIST_NUMBERS, hint: "1.", turn: Turn::Into(|| Kind::Numbered) },
    SlashItem { label: "To-do list", group: "Lists", icon: style::ICON_CHECK_SQUARE, hint: "[]", turn: Turn::Into(|| Kind::Task { checked: false }) },
    SlashItem { label: "Code", group: "Insert", icon: style::ICON_CODE, hint: "```", turn: Turn::Into(|| Kind::Code { lang: String::new() }) },
    SlashItem { label: "Image", group: "Insert", icon: style::ICON_IMAGE, hint: "", turn: Turn::Into(|| Kind::Image { alt: String::new() }) },
    SlashItem { label: "Link to note", group: "Insert", icon: style::ICON_LINK, hint: "[[", turn: Turn::Link },
];

fn fold(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// The items whose label contains `query`, ignoring case and punctuation.
pub fn slash_matches(query: &str) -> Vec<&'static SlashItem> {
    let query = fold(query);
    SLASH_ITEMS.iter().filter(|item| fold(item.label).contains(&query)).collect()
}

/// Where the `[[` of the link being typed starts, when the caret at byte
/// `caret` sits inside one that is not closed yet.
pub fn link_start(text: &str, caret: usize) -> Option<usize> {
    let before = text.get(..caret)?;
    let start = before.rfind("[[")?;
    let typed = &before[start + 2..];
    (!typed.contains([']', '[', '\n'])).then_some(start)
}

/// The titles that contain `query`, ignoring case and punctuation, those
/// that start with it first.
pub fn link_matches<'a>(titles: &'a [String], query: &str) -> Vec<&'a str> {
    let query = fold(query);
    let (mut starts, mut contains) = (Vec::new(), Vec::new());
    for title in titles {
        let folded = fold(title);
        if folded.starts_with(&query) {
            starts.push(title.as_str());
        } else if folded.contains(&query) {
            contains.push(title.as_str());
        }
    }
    starts.extend(contains);
    starts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape(doc: &Doc) -> Vec<(Kind, usize, &str)> {
        doc.blocks.iter().map(|b| (b.kind.clone(), b.depth, b.text.as_str())).collect()
    }

    fn texts(doc: &Doc) -> Vec<&str> {
        doc.blocks.iter().map(|b| b.text.as_str()).collect()
    }

    fn task(checked: bool) -> Kind {
        Kind::Task { checked }
    }

    fn code(lang: &str) -> Kind {
        Kind::Code { lang: lang.into() }
    }

    /// Runs `cmd` with the cursor at `offset` of the `ix`-th block; returns
    /// where the caret went as (block index, range).
    fn run(doc: &mut Doc, ix: usize, offset: usize, cmd: Command) -> Option<(usize, Range<usize>)> {
        select(doc, ix, offset..offset, cmd)
    }

    fn select(
        doc: &mut Doc,
        ix: usize,
        range: Range<usize>,
        cmd: Command,
    ) -> Option<(usize, Range<usize>)> {
        let caret = doc.apply(Caret { block: doc.blocks[ix].id, range }, cmd)?;
        Some((doc.index(caret.block).unwrap(), caret.range))
    }

    #[test]
    fn each_kind_of_block_is_read_from_markdown() {
        let doc = Doc::parse(
            "# One\n\n## Two\n\n### Three\n\nSome **bold** text\n\n- a\n  - b\n\n1. first\n2. second\n\n\
             - [ ] todo\n- [x] done\n\n```rust\nlet x = 1;\n```",
        );
        assert_eq!(
            shape(&doc),
            [
                (Kind::Heading(1), 0, "One"),
                (Kind::Heading(2), 0, "Two"),
                (Kind::Heading(3), 0, "Three"),
                (Kind::Paragraph, 0, "Some **bold** text"),
                (Kind::Bullet, 0, "a"),
                (Kind::Bullet, 1, "b"),
                (Kind::Numbered, 0, "first"),
                (Kind::Numbered, 0, "second"),
                (task(false), 0, "todo"),
                (task(true), 0, "done"),
                (code("rust"), 0, "let x = 1;"),
            ]
        );
    }

    #[test]
    fn an_empty_body_is_one_empty_paragraph() {
        assert_eq!(shape(&Doc::parse("")), [(Kind::Paragraph, 0, "")]);
        assert_eq!(Doc::parse("").to_markdown(), "");
    }

    #[test]
    fn markdown_the_editor_does_not_model_is_kept_as_written() {
        let doc = Doc::parse("> quoted\n> more\n\ntext\n\n| a | b |\n| - | - |\n| 1 | 2 |\n\n#### Four");
        assert_eq!(
            shape(&doc),
            [
                (Kind::Raw, 0, "> quoted\n> more"),
                (Kind::Paragraph, 0, "text"),
                (Kind::Raw, 0, "| a | b |\n| - | - |\n| 1 | 2 |\n\n#### Four"),
            ]
        );
    }

    #[test]
    fn a_list_with_more_than_a_paragraph_in_an_item_stays_raw() {
        let quote_in_item = "- a\n\n  > quoted";
        assert_eq!(shape(&Doc::parse(quote_in_item)), [(Kind::Raw, 0, quote_in_item)]);
        let starts_at_three = "3. c\n4. d";
        assert_eq!(shape(&Doc::parse(starts_at_three)), [(Kind::Raw, 0, starts_at_three)]);
    }

    #[test]
    fn canonical_markdown_round_trips() {
        let md = "# Plan\n\n## Steps\n\n### Detail\n\nA paragraph with `code` and a [link](https://example.com).\n\n\
                  - one\n  - nested\n    - deeper\n- two\n1. first\n2. second\n   - under second\n3. third\n\
                  - [ ] open\n- [x] closed\n\n\
                  ```rust\nfn main() {\n    println!(\"hi\");\n}\n```\n\n\
                  | a | b |\n| - | - |\n| 1 | 2 |\n\n\
                  > a quote\n> on two lines\n\n\
                  last line";
        assert_eq!(Doc::parse(md).to_markdown(), md);
    }

    #[test]
    fn non_canonical_markdown_is_normalized_and_then_stable() {
        let doc = Doc::parse("* a\n* b\n\n\n+ c\n\nTitle\n\n    indented\n");
        let md = doc.to_markdown();
        assert_eq!(md, "- a\n- b\n- c\n\nTitle\n\n```\nindented\n```");
        assert_eq!(Doc::parse(&md).to_markdown(), md);
    }

    #[test]
    fn a_numbered_list_counts_per_depth_and_restarts_after_other_blocks() {
        let mut doc = Doc::parse("1. a\n2. b\n\ntext\n\n1. c");
        assert_eq!(
            doc.rows().iter().map(|r| r.number).collect::<Vec<_>>(),
            [Some(1), Some(2), None, Some(1)]
        );
        run(&mut doc, 0, 1, Command::Enter);
        doc.set_text(doc.blocks[1].id, "new");
        assert_eq!(doc.to_markdown(), "1. a\n2. new\n3. b\n\ntext\n\n1. c");
    }

    #[test]
    fn nested_items_indent_to_their_parent_s_text() {
        let md = "1. a\n2. b\n3. c\n4. d\n5. e\n6. f\n7. g\n8. h\n9. i\n   - under nine\n10. j\n    - under ten\n\
                  - [ ] task\n  - under task";
        let doc = Doc::parse(md);
        assert_eq!(shape(&doc)[9..], [
            (Kind::Bullet, 1, "under nine"),
            (Kind::Numbered, 0, "j"),
            (Kind::Bullet, 1, "under ten"),
            (task(false), 0, "task"),
            (Kind::Bullet, 1, "under task"),
        ]);
        assert_eq!(doc.to_markdown(), md);
    }

    #[test]
    fn text_that_looks_like_block_syntax_is_escaped_and_read_back() {
        let mut doc = Doc::parse("");
        let id = doc.blocks[0].id;
        for (text, md) in [
            ("# not a heading", "\\# not a heading"),
            ("- not a list", "\\- not a list"),
            ("1. not numbered", "1\\. not numbered"),
            ("> not a quote", "\\> not a quote"),
            ("---", "\\---"),
            ("```", "\\```"),
            ("#hashtag and 1.5 stay", "#hashtag and 1.5 stay"),
            ("first\n# second line", "first\n\\# second line"),
        ] {
            doc.set_text(id, text);
            assert_eq!(doc.to_markdown(), md);
            assert_eq!(shape(&Doc::parse(md)), [(Kind::Paragraph, 0, text)]);
        }
    }

    #[test]
    fn a_list_item_escapes_its_text_too() {
        let mut doc = Doc::parse("- a");
        doc.set_text(doc.blocks[0].id, "# x");
        assert_eq!(doc.to_markdown(), "- \\# x");
        assert_eq!(shape(&Doc::parse("- \\# x")), [(Kind::Bullet, 0, "# x")]);
    }

    #[test]
    fn code_is_fenced_past_the_backticks_it_holds() {
        let md = "````md\n```rust\nx\n```\n````";
        let doc = Doc::parse(md);
        assert_eq!(shape(&doc), [(code("md"), 0, "```rust\nx\n```")]);
        assert_eq!(doc.to_markdown(), md);
    }

    #[test]
    fn empty_blocks_are_not_written_but_empty_code_is() {
        let mut doc = Doc::parse("a");
        run(&mut doc, 0, 1, Command::Enter);
        run(&mut doc, 1, 0, Command::Enter);
        doc.set_text(doc.blocks[2].id, "b");
        assert_eq!(texts(&doc), ["a", "", "b"]);
        assert_eq!(doc.to_markdown(), "a\n\nb");
        doc.set_kind(doc.blocks[1].id, code(""));
        assert_eq!(doc.to_markdown(), "a\n\n```\n```\n\nb");
    }

    #[test]
    fn enter_splits_a_paragraph_at_the_caret() {
        let mut doc = Doc::parse("hello world");
        assert_eq!(run(&mut doc, 0, 5, Command::Enter), Some((1, 0..0)));
        assert_eq!(shape(&doc), [(Kind::Paragraph, 0, "hello"), (Kind::Paragraph, 0, " world")]);
    }

    #[test]
    fn enter_replaces_the_selection() {
        let mut doc = Doc::parse("hello world");
        assert_eq!(select(&mut doc, 0, 2..9, Command::Enter), Some((1, 0..0)));
        assert_eq!(texts(&doc), ["he", "ld"]);
    }

    #[test]
    fn enter_in_a_list_continues_it_and_a_new_task_is_unchecked() {
        let mut doc = Doc::parse("- a\n  - [x] done");
        assert_eq!(run(&mut doc, 1, 4, Command::Enter), Some((2, 0..0)));
        assert_eq!(
            shape(&doc),
            [(Kind::Bullet, 0, "a"), (task(true), 1, "done"), (task(false), 1, "")]
        );
        assert_eq!(run(&mut doc, 0, 1, Command::Enter), Some((1, 0..0)));
        assert_eq!(shape(&doc)[1], (Kind::Bullet, 0, ""));
    }

    #[test]
    fn enter_after_a_heading_starts_a_paragraph() {
        let mut doc = Doc::parse("# Title");
        assert_eq!(run(&mut doc, 0, 5, Command::Enter), Some((1, 0..0)));
        assert_eq!(shape(&doc), [(Kind::Heading(1), 0, "Title"), (Kind::Paragraph, 0, "")]);
    }

    #[test]
    fn enter_at_the_start_of_a_block_opens_an_empty_one_above_it() {
        let mut doc = Doc::parse("# Title");
        assert_eq!(run(&mut doc, 0, 0, Command::Enter), Some((1, 0..0)));
        assert_eq!(shape(&doc), [(Kind::Paragraph, 0, ""), (Kind::Heading(1), 0, "Title")]);
    }

    #[test]
    fn enter_on_an_empty_list_item_outdents_then_leaves_the_list() {
        let mut doc = Doc::parse("- a\n  - b");
        run(&mut doc, 1, 1, Command::Enter);
        assert_eq!(shape(&doc)[2], (Kind::Bullet, 1, ""));
        assert_eq!(run(&mut doc, 2, 0, Command::Enter), Some((2, 0..0)));
        assert_eq!(shape(&doc)[2], (Kind::Bullet, 0, ""));
        assert_eq!(run(&mut doc, 2, 0, Command::Enter), Some((2, 0..0)));
        assert_eq!(shape(&doc)[2], (Kind::Paragraph, 0, ""));
    }

    #[test]
    fn enter_in_code_is_left_to_the_input_until_an_empty_last_line() {
        let mut doc = Doc::parse("```\nlet x;\n```");
        assert_eq!(run(&mut doc, 0, 6, Command::Enter), None);
        doc.set_text(doc.blocks[0].id, "let x;\n");
        assert_eq!(run(&mut doc, 0, 3, Command::Enter), None, "not on the last line");
        assert_eq!(run(&mut doc, 0, 7, Command::Enter), Some((1, 0..0)));
        assert_eq!(shape(&doc), [(code(""), 0, "let x;"), (Kind::Paragraph, 0, "")]);
    }

    #[test]
    fn shift_enter_is_a_line_break_in_a_paragraph_and_a_new_item_in_a_list() {
        let mut doc = Doc::parse("text\n\n- a");
        assert_eq!(run(&mut doc, 0, 4, Command::ShiftEnter), None);
        assert_eq!(run(&mut doc, 1, 1, Command::ShiftEnter), Some((2, 0..0)));
        assert_eq!(shape(&doc)[2], (Kind::Bullet, 0, ""));
    }

    #[test]
    fn enter_on_a_typed_fence_opens_a_code_block() {
        let mut doc = Doc::parse("");
        doc.set_text(doc.blocks[0].id, "```rust");
        assert_eq!(run(&mut doc, 0, 7, Command::TextChanged), None, "the language is still being typed");
        assert_eq!(run(&mut doc, 0, 7, Command::Enter), Some((0, 0..0)));
        assert_eq!(shape(&doc), [(code("rust"), 0, "")]);
    }

    #[test]
    fn backspace_at_the_start_first_makes_a_paragraph_then_joins_the_block_above() {
        let mut doc = Doc::parse("above\n\n- item");
        assert_eq!(run(&mut doc, 1, 2, Command::Backspace), None, "mid-text is the input's");
        assert_eq!(select(&mut doc, 1, 0..2, Command::Backspace), None, "so is a selection");
        assert_eq!(run(&mut doc, 1, 0, Command::Backspace), Some((1, 0..0)));
        assert_eq!(shape(&doc), [(Kind::Paragraph, 0, "above"), (Kind::Paragraph, 0, "item")]);
        assert_eq!(run(&mut doc, 1, 0, Command::Backspace), Some((0, 5..5)));
        assert_eq!(shape(&doc), [(Kind::Paragraph, 0, "aboveitem")]);
        assert_eq!(run(&mut doc, 0, 0, Command::Backspace), Some((0, 0..0)));
        assert_eq!(texts(&doc), ["aboveitem"]);
    }

    #[test]
    fn backspace_on_a_nested_item_drops_its_depth_with_its_kind() {
        let mut doc = Doc::parse("- a\n  - b");
        run(&mut doc, 1, 0, Command::Backspace);
        assert_eq!(shape(&doc)[1], (Kind::Paragraph, 0, "b"));
    }

    #[test]
    fn delete_at_the_end_pulls_the_next_block_in() {
        let mut doc = Doc::parse("one\n\n## two");
        assert_eq!(run(&mut doc, 0, 1, Command::Delete), None);
        assert_eq!(run(&mut doc, 0, 3, Command::Delete), Some((0, 3..3)));
        assert_eq!(shape(&doc), [(Kind::Paragraph, 0, "onetwo")]);
        assert_eq!(run(&mut doc, 0, 6, Command::Delete), None, "nothing below");
    }

    #[test]
    fn indent_goes_one_level_under_the_item_above_and_no_further() {
        let mut doc = Doc::parse("- a\n- b\n- c");
        assert_eq!(run(&mut doc, 0, 0, Command::Indent), Some((0, 0..0)));
        assert_eq!(doc.blocks[0].depth, 0, "the first item has nothing to nest under");
        run(&mut doc, 1, 0, Command::Indent);
        run(&mut doc, 1, 0, Command::Indent);
        assert_eq!(doc.blocks[1].depth, 1);
        run(&mut doc, 2, 0, Command::Indent);
        run(&mut doc, 2, 0, Command::Indent);
        run(&mut doc, 2, 0, Command::Indent);
        assert_eq!(doc.blocks[2].depth, 2);
        assert_eq!(doc.to_markdown(), "- a\n  - b\n    - c");
        run(&mut doc, 2, 0, Command::Outdent);
        run(&mut doc, 1, 0, Command::Outdent);
        run(&mut doc, 1, 0, Command::Outdent);
        assert_eq!(doc.to_markdown(), "- a\n- b\n  - c");
    }

    #[test]
    fn tab_is_swallowed_in_prose_and_typed_in_code() {
        let mut doc = Doc::parse("text\n\n```\nx\n```");
        assert_eq!(select(&mut doc, 0, 1..3, Command::Indent), Some((0, 1..3)));
        assert_eq!(run(&mut doc, 0, 0, Command::Outdent), Some((0, 0..0)));
        assert_eq!(run(&mut doc, 1, 0, Command::Indent), None);
        assert_eq!(run(&mut doc, 1, 0, Command::Outdent), None);
        assert_eq!(doc.to_markdown(), "text\n\n```\nx\n```");
    }

    #[test]
    fn a_typed_prefix_names_its_kind_and_how_much_to_strip() {
        assert_eq!(shortcut("# "), Some((Kind::Heading(1), 2)));
        assert_eq!(shortcut("## x"), Some((Kind::Heading(2), 3)));
        assert_eq!(shortcut("### x"), Some((Kind::Heading(3), 4)));
        assert_eq!(shortcut("- "), Some((Kind::Bullet, 2)));
        assert_eq!(shortcut("* x"), Some((Kind::Bullet, 2)));
        assert_eq!(shortcut("+ x"), Some((Kind::Bullet, 2)));
        assert_eq!(shortcut("1. "), Some((Kind::Numbered, 3)));
        assert_eq!(shortcut("[] "), Some((task(false), 3)));
        assert_eq!(shortcut("[ ] x"), Some((task(false), 4)));
        assert_eq!(shortcut("[x] x"), Some((task(true), 4)));
        assert_eq!(shortcut("- [ ] buy milk"), Some((task(false), 6)));
        assert_eq!(shortcut("```rust"), Some((code("rust"), 7)));
        assert_eq!(shortcut("```"), Some((code(""), 3)));
        assert_eq!(shortcut("#"), None);
        assert_eq!(shortcut("#tag"), None);
        assert_eq!(shortcut("-dash"), None);
        assert_eq!(shortcut("plain"), None);
    }

    #[test]
    fn typing_a_prefix_converts_the_paragraph_and_keeps_the_caret_on_its_text() {
        let mut doc = Doc::parse("");
        let id = doc.blocks[0].id;
        doc.set_text(id, "# Title");
        assert_eq!(run(&mut doc, 0, 7, Command::TextChanged), Some((0, 5..5)));
        assert_eq!(shape(&doc), [(Kind::Heading(1), 0, "Title")]);
        assert_eq!(run(&mut doc, 0, 5, Command::TextChanged), None, "a heading has no shortcuts");

        doc.set_kind(id, Kind::Paragraph);
        doc.set_text(id, "- ");
        assert_eq!(run(&mut doc, 0, 2, Command::TextChanged), Some((0, 0..0)));
        assert_eq!(shape(&doc), [(Kind::Bullet, 0, "")]);
        doc.set_text(id, "[ ] milk");
        assert_eq!(run(&mut doc, 0, 4, Command::TextChanged), Some((0, 0..0)));
        assert_eq!(shape(&doc), [(task(false), 0, "milk")]);
    }

    #[test]
    fn a_bullet_only_turns_into_a_task() {
        let mut doc = Doc::parse("- a");
        doc.set_text(doc.blocks[0].id, "# a");
        assert_eq!(run(&mut doc, 0, 2, Command::TextChanged), None);
        assert_eq!(shape(&doc), [(Kind::Bullet, 0, "# a")]);
    }

    #[test]
    fn a_task_toggles_and_other_blocks_do_not() {
        let mut doc = Doc::parse("- [ ] a\n- b");
        doc.toggle_task(doc.blocks[0].id);
        doc.toggle_task(doc.blocks[1].id);
        assert_eq!(doc.to_markdown(), "- [x] a\n- b");
        doc.toggle_task(doc.blocks[0].id);
        assert_eq!(doc.to_markdown(), "- [ ] a\n- b");
    }

    #[test]
    fn choosing_a_kind_that_is_not_a_list_drops_the_nesting() {
        let mut doc = Doc::parse("- a\n  - b");
        doc.set_kind(doc.blocks[1].id, Kind::Numbered);
        assert_eq!(doc.to_markdown(), "- a\n  1. b");
        doc.set_kind(doc.blocks[1].id, Kind::Heading(2));
        assert_eq!(doc.to_markdown(), "- a\n\n## b");
    }

    #[test]
    fn a_link_starts_at_the_last_open_double_bracket_before_the_caret() {
        assert_eq!(link_start("see [[Ru", 8), Some(4));
        assert_eq!(link_start("see [[Rust]] and [[G", 20), Some(17));
        assert_eq!(link_start("see [[Rust]] after", 18), None, "closed");
        assert_eq!(link_start("see [[Ru", 3), None, "the caret is before it");
        assert_eq!(link_start("[[a\nb", 5), None, "a link stays on one line");
    }

    #[test]
    fn link_matches_put_titles_that_start_with_the_query_first() {
        let titles = ["Trust".to_owned(), "Rust".to_owned(), "GPUI".to_owned(), "Rust book".to_owned()];
        assert_eq!(link_matches(&titles, "rust"), ["Rust", "Rust book", "Trust"]);
        assert_eq!(link_matches(&titles, ""), ["Trust", "Rust", "GPUI", "Rust book"]);
        assert!(link_matches(&titles, "zzz").is_empty());
    }

    #[test]
    fn the_slash_menu_filters_by_label() {
        let labels = |q| slash_matches(q).iter().map(|i| i.label).collect::<Vec<_>>();
        assert_eq!(
            labels(""),
            [
                "Text",
                "Heading 1",
                "Heading 2",
                "Heading 3",
                "Bulleted list",
                "Numbered list",
                "To-do list",
                "Code",
                "Image",
                "Link to note"
            ]
        );
        assert_eq!(labels("head"), ["Heading 1", "Heading 2", "Heading 3"]);
        assert_eq!(labels("LIST"), ["Bulleted list", "Numbered list", "To-do list"]);
        assert_eq!(labels("todo"), ["To-do list"]);
        assert_eq!(labels("heading 2"), ["Heading 2"]);
        assert_eq!(labels("zzz"), Vec::<&str>::new());
        assert!(matches!(slash_matches("code")[0].turn, Turn::Into(kind) if kind() == code("")));
        assert!(matches!(slash_matches("link")[0].turn, Turn::Link));
    }

    fn image() -> Kind {
        Kind::Image { alt: String::new() }
    }

    #[test]
    fn a_picture_on_disk_on_its_own_line_is_an_image_block() {
        let md = "intro\n\n![a \\[cat\\]](</Users/me/My Pics/cat.png>)\n\n![](https://x.dev/cat.png)";
        let doc = Doc::parse(md);
        assert_eq!(
            shape(&doc),
            [
                (Kind::Paragraph, 0, "intro"),
                (Kind::Image { alt: "a [cat]".into() }, 0, "/Users/me/My Pics/cat.png"),
                (Kind::Paragraph, 0, "![](https://x.dev/cat.png)"),
            ]
        );
        assert_eq!(doc.to_markdown(), md);
    }

    #[test]
    fn a_body_ending_in_a_picture_keeps_a_line_to_type_in_under_it() {
        let doc = Doc::parse("![](</a.png>)");
        assert_eq!(shape(&doc), [(image(), 0, "/a.png"), (Kind::Paragraph, 0, "")]);
        assert_eq!(doc.to_markdown(), "![](</a.png>)");
    }

    #[test]
    fn pictures_take_the_place_of_an_empty_line_or_go_under_text() {
        let mut doc = Doc::parse("one\n\ntwo");
        let caret = doc.insert_images(id(&doc, "one"), &["/a.png".into(), "/b.png".into()]).unwrap();
        assert_eq!(caret, Caret::at(id(&doc, "two"), 0));
        assert_eq!(texts(&doc), ["one", "/a.png", "/b.png", "two"]);

        let mut doc = Doc::parse("");
        let caret = doc.insert_images(doc.blocks[0].id, &["/a.png".into()]).unwrap();
        assert_eq!(shape(&doc), [(image(), 0, "/a.png"), (Kind::Paragraph, 0, "")]);
        assert_eq!(caret, Caret::at(doc.blocks[1].id, 0));
    }

    #[test]
    fn keys_beside_a_picture_never_merge_its_path_into_text() {
        let mut doc = Doc::parse("above\n\n![](</a.png>)\n\nbelow");
        assert_eq!(run(&mut doc, 2, 0, Command::Backspace), Some((2, 0..0)), "text under it stays put");
        assert_eq!(run(&mut doc, 0, 5, Command::Delete), Some((0, 5..5)));
        assert_eq!(doc.to_markdown(), "above\n\n![](</a.png>)\n\nbelow");
        doc.set_text(doc.blocks[2].id, "");
        assert_eq!(run(&mut doc, 2, 0, Command::Backspace), Some((2, 0..0)), "the last line stays");
        run(&mut doc, 0, 5, Command::Enter);
        doc.move_block(doc.blocks[1].id, Place::After(doc.blocks[2].id));
        assert_eq!(texts(&doc), ["above", "/a.png", "", ""]);
        assert_eq!(run(&mut doc, 2, 0, Command::Backspace), Some((0, 5..5)), "an empty line under it goes");
        assert_eq!(texts(&doc), ["above", "/a.png", ""]);
    }

    #[test]
    fn removing_or_moving_the_last_text_away_leaves_a_line_under_the_pictures() {
        let mut doc = Doc::parse("![](</a.png>)\n\nx");
        doc.remove(id(&doc, "x"));
        assert_eq!(shape(&doc), [(image(), 0, "/a.png"), (Kind::Paragraph, 0, "")]);
        let mut doc = Doc::parse("x\n\n![](</a.png>)\n\ny");
        assert!(doc.move_down(id(&doc, "/a.png")));
        assert_eq!(texts(&doc), ["x", "y", "/a.png", ""]);
    }

    /// The id of the block whose text is `text`.
    fn id(doc: &Doc, text: &str) -> BlockId {
        doc.blocks.iter().find(|b| b.text == text).unwrap().id
    }

    #[test]
    fn a_moved_item_carries_the_items_nested_under_it() {
        let mut doc = Doc::parse("- a\n  - a1\n    - a2\n- b\n- c");
        assert_eq!(doc.subtree(id(&doc, "a")), Some(0..3));
        assert_eq!(doc.subtree(id(&doc, "a1")), Some(1..3));
        assert_eq!(doc.subtree(id(&doc, "b")), Some(3..4));
        assert!(doc.move_block(id(&doc, "a"), Place::After(id(&doc, "c"))));
        assert_eq!(doc.to_markdown(), "- b\n- c\n- a\n  - a1\n    - a2");
        assert!(doc.move_block(id(&doc, "a"), Place::Before(id(&doc, "c"))));
        assert_eq!(doc.to_markdown(), "- b\n- a\n  - a1\n    - a2\n- c");
    }

    #[test]
    fn a_nested_item_dropped_at_the_top_becomes_a_top_level_item() {
        let mut doc = Doc::parse("1. a\n   1. a1\n      - a2\n2. b");
        assert!(doc.move_block(id(&doc, "a1"), Place::Before(id(&doc, "a"))));
        assert_eq!(doc.to_markdown(), "1. a1\n   - a2\n2. a\n3. b");

        let mut doc = Doc::parse("text\n\n- a\n  - a1");
        assert!(doc.move_block(id(&doc, "a1"), Place::Before(id(&doc, "text"))));
        assert_eq!(doc.to_markdown(), "- a1\n\ntext\n\n- a");
    }

    #[test]
    fn dropping_under_a_row_with_nested_items_makes_the_first_of_them() {
        let mut doc = Doc::parse("- a\n  - a1\n- b\n  - b1");
        assert!(doc.move_block(id(&doc, "b"), Place::After(id(&doc, "a"))));
        assert_eq!(doc.to_markdown(), "- a\n  - b\n    - b1\n  - a1");
        assert!(doc.move_block(id(&doc, "b"), Place::After(id(&doc, "a1"))));
        assert_eq!(doc.to_markdown(), "- a\n  - a1\n  - b\n    - b1");
    }

    #[test]
    fn a_paragraph_dropped_into_a_list_splits_it() {
        let mut doc = Doc::parse("- a\n  - a1\n\ntext");
        assert!(doc.move_block(id(&doc, "text"), Place::After(id(&doc, "a"))));
        assert_eq!(doc.to_markdown(), "- a\n\ntext\n\n- a1");
    }

    #[test]
    fn a_drop_inside_what_is_moved_or_where_it_already_is_changes_nothing() {
        let md = "- a\n  - a1\n- b";
        let mut doc = Doc::parse(md);
        let (a, a1, b) = (id(&doc, "a"), id(&doc, "a1"), id(&doc, "b"));
        for (moved, place) in [
            (a, Place::Before(a)),
            (a, Place::After(a)),
            (a, Place::Before(a1)),
            (a, Place::After(a1)),
            (a, Place::Before(b)),
            (b, Place::After(a1)),
            (a1, Place::After(a)),
            (a1, Place::Before(b)),
            (a, Place::After(99)),
        ] {
            assert!(!doc.accepts(moved, place), "{moved} {place:?}");
            assert!(!doc.move_block(moved, place), "{moved} {place:?}");
            assert_eq!(doc.to_markdown(), md);
        }
        assert!(doc.accepts(b, Place::Before(a1)));
    }

    #[test]
    fn moving_up_and_down_swaps_with_the_sibling_and_what_it_holds() {
        let mut doc = Doc::parse("- a\n  - a1\n- b\n  - b1\n\ntext");
        assert!(doc.move_up(id(&doc, "b")));
        assert_eq!(doc.to_markdown(), "- b\n  - b1\n- a\n  - a1\n\ntext");
        assert!(doc.move_down(id(&doc, "b")));
        assert_eq!(doc.to_markdown(), "- a\n  - a1\n- b\n  - b1\n\ntext");
        assert!(doc.move_up(id(&doc, "text")));
        assert_eq!(doc.to_markdown(), "- a\n  - a1\n\ntext\n\n- b\n  - b1");
        assert!(doc.move_down(id(&doc, "a")));
        assert_eq!(doc.to_markdown(), "text\n\n- a\n  - a1\n- b\n  - b1");
    }

    #[test]
    fn a_first_child_moves_up_past_its_parent_and_a_last_child_down_past_the_next_item() {
        let mut doc = Doc::parse("- a\n  - a1\n  - a2\n- b\n  - b1");
        assert!(doc.move_up(id(&doc, "a1")));
        assert_eq!(doc.to_markdown(), "- a1\n- a\n  - a2\n- b\n  - b1");
        assert!(doc.move_down(id(&doc, "a2")));
        assert_eq!(doc.to_markdown(), "- a1\n- a\n- b\n  - b1\n- a2");
    }

    #[test]
    fn moving_past_either_end_changes_nothing() {
        let md = "1. a\n2. b\n   - b1";
        let mut doc = Doc::parse(md);
        assert!(!doc.move_up(id(&doc, "a")));
        assert!(!doc.move_down(id(&doc, "b")));
        assert!(!doc.move_down(id(&doc, "b1")));
        assert!(!doc.move_up(99));
        assert_eq!(doc.to_markdown(), md);
        assert!(doc.move_down(id(&doc, "a")));
        assert_eq!(doc.to_markdown(), "1. b\n   - b1\n2. a");
    }

    #[test]
    fn enter_in_a_title_starts_the_body_with_the_text_after_the_caret() {
        let mut doc = Doc::parse("- a");
        let caret = doc.open_first("tail".into());
        assert_eq!(caret, Caret::at(doc.blocks[0].id, 0));
        assert_eq!(doc.to_markdown(), "tail\n\n- a");
        doc.open_first(String::new());
        assert_eq!(texts(&doc), ["", "tail", "a"]);
        let caret = doc.open_first(String::new());
        assert_eq!(caret, Caret::at(doc.blocks[0].id, 0));
        assert_eq!(texts(&doc), ["", "tail", "a"], "an empty first block is reused");
    }

    #[test]
    fn only_a_first_paragraph_gives_its_text_to_the_title() {
        let mut doc = Doc::parse("one\n\n# two");
        assert_eq!(doc.take_first().as_deref(), Some("one"));
        assert_eq!(doc.to_markdown(), "# two");
        assert_eq!(doc.take_first(), None);
        assert_eq!(doc.to_markdown(), "# two");

        let mut doc = Doc::parse("only");
        assert_eq!(doc.take_first().as_deref(), Some("only"));
        assert_eq!(shape(&doc), [(Kind::Paragraph, 0, "")], "the body keeps a block to type in");
    }
}
