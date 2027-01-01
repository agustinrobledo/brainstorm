use crate::bruma::{self, Mist};
use crate::canvas::Canvas;
use crate::card_text::{
    self, CHECKBOX, CODE_PAD, CardKind, CardLayout, HOST_ROW_HEIGHT, Line, Marker, Marks, PROGRESS,
    Title,
};
use crate::editor::Editor;
use crate::interaction::{CONNECT_HANDLE_RADIUS, RESIZE_HANDLE};
use crate::kind::{self, OpenTarget};
use crate::style::{
    self, Colors, ICON_ARROW_UP_RIGHT, ICON_CHECK, ICON_FILE, ICON_IMAGE, ICON_LINK, ICON_NOTE, ICON_PLAY, ICON_WARNING_CIRCLE, TextStyle, Typography as _, len,
    motion, space,
    text, weight,
};
use brain_core::{GROUP_HEADER, Node, NodeId, NodeKind, Shot, Source};
use gpui::{
    AnimationExt as _, AnyElement, ObjectFit, BoxShadow, Bounds, Context, Div, ElementId, FontStyle, FontWeight, HighlightStyle, InteractiveElement as _,
    IntoElement, MouseButton, ParentElement as _, Pixels, SharedString,
    StatefulInteractiveElement as _, StyledText, StyledImage as _, Styled as _, div, img, linear_color_stop, linear_gradient,
    point, prelude::FluentBuilder as _, px, svg,
};
use gpui_component::ActiveTheme as _;
use gpui_component::input::Input;
use std::ops::Range;
use std::path::Path;

pub struct Chrome {
    pub selected: bool,
    /// Letting go now would connect to this node, or put what is dragged in this group.
    pub target: bool,
    pub dimmed: bool,
    /// Claude is reading this card: it glows.
    pub reading: bool,
    /// Claude just made or changed this node.
    pub fresh: Fresh,
    /// The title is being carried in from a link and must not show twice.
    pub hide_title: bool,
    /// How much of the card's content shows, from `detail`: 0 leaves a blank block.
    pub detail: f32,
    /// A file node whose file is no longer where it points.
    pub missing: bool,
}

/// How a node Claude just made or changed shows it: a card under the mist, a
/// shape or group in a glow.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fresh {
    No,
    /// It glows this strongly, 0 to 1.
    Glow(f32),
    Mist(Mist),
}

impl Fresh {
    /// How strongly it glows, 0 when it is not.
    pub fn glow(self) -> f32 {
        if let Self::Glow(strength) = self { strength } else { 0.0 }
    }
}

impl Chrome {
    fn mist(&self) -> Option<Mist> {
        if let Fresh::Mist(mist) = self.fresh { Some(mist) } else { None }
    }
}

/// Zoomed out past `FAR` a card is a blank block and its text is not laid
/// out; zoomed in past `NEAR` it shows everything. In between it fades, so
/// nothing pops while zooming.
const FAR: f32 = 0.3;
const NEAR: f32 = 0.45;

/// How much of a card's content shows at `zoom`, 0 to 1.
pub fn detail(zoom: f32) -> f32 {
    ((zoom - FAR) / (NEAR - FAR)).clamp(0.0, 1.0)
}

/// Narrower than this on screen, a card's title does not go inside it but
/// under it, where there is room to read it.
const MIN_LABEL_ROOM: f32 = 40.;
/// A title inside a card wraps to at most this many lines.
const INSIDE_LINES: usize = 3;
/// A title outside a card: at most this wide and this many lines.
const BELOW_WIDTH: f32 = 140.;
const BELOW_LINES: usize = 2;
/// Squeezed to its card's width beside a neighbor's title, it may take more.
const NARROW_LINES: usize = 4;
/// The kind icon in a card with nothing else to show, as a share of the
/// card's smaller side, between these sizes on screen. Smaller cards show none.
const ICON_SHARE: f32 = 0.6;
const ICON_MIN: f32 = 10.;
const ICON_MAX: f32 = 24.;

/// A node drawn too far out to read its card, for `far_marks`.
pub struct Far<'a> {
    pub node: &'a Node,
    pub bounds: Bounds<Pixels>,
    pub dimmed: bool,
    /// Inside a group, whose name stands for it.
    pub in_group: bool,
}

/// What stands for each node's content when the canvas is too far out to
/// read the cards: a group's name on a chip over the cards it frames; a
/// card's title wrapped inside its block, or under it when the block is too
/// narrow and nothing is there; a kind icon for a card with no title and no
/// picture. Cards in a group show nothing: the group's name stands for them.
/// Pictures stay on the cards themselves (`far_face`). `shown` fades all of
/// it in as the cards' content fades out. `occupied` is every card on screen,
/// which a title under a card must not cover. Placed outside the zoomed
/// layer, so it does not scale.
pub fn far_marks(items: &[Far], occupied: &[Bounds<Pixels>], shown: f32, window: &gpui::Window, cx: &gpui::App) -> Vec<AnyElement> {
    if shown <= 0.0 {
        return Vec::new();
    }
    let c = style::colors(cx);
    let mut taken: Vec<Bounds<Pixels>> = Vec::new();
    let mut marks = Vec::new();
    // Groups first: their names matter most and take their place before any
    // card's title goes looking for room.
    let groups = items.iter().filter(|f| f.node.kind == NodeKind::Group);
    let cards = items.iter().filter(|f| f.node.kind != NodeKind::Group && !f.in_group);
    for far in groups.chain(cards) {
        let opacity = shown * if far.dimmed { style::DIM_OPACITY } else { 1.0 };
        let title = far.node.title.trim();
        let b = far.bounds;
        let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
        let mark = div().absolute().opacity(opacity);
        if far.node.kind == NodeKind::Group {
            let room = w - space::XS * 2.;
            if title.is_empty() || room < MIN_LABEL_ROOM {
                continue;
            }
            let chip = mark
                .debug_selector(|| format!("far-label {}", far.node.title))
                .left(b.origin.x + px(space::XS))
                .top(b.origin.y + px(space::XS))
                .max_w(px(room))
                .truncate()
                .px(len(space::XS))
                .py(len(space::XXS))
                .rounded(len(style::RADII.s))
                .bg(c.popup)
                .shadow(style::shadow_card(&c))
                .text_color(c.neutral_10)
                .text_style(text::M)
                .font_weight(weight::HEAVY)
                .child(far.node.title.clone());
            let width = (card_text::text_width(title, text::M, window, cx) * 1.05 + space::XS * 2.).min(room);
            taken.push(Bounds::new(
                point(b.origin.x + px(space::XS), b.origin.y + px(space::XS)),
                gpui::size(px(width), px(text::M.line + space::XXS * 2.)),
            ));
            marks.push(chip.into_any_element());
            continue;
        }
        let has_picture = far_picture(far.node);
        let inset = space::XXS;
        let inner = w - inset * 2.;
        let lines_inside = (((h - inset * 2.) / text::XS.line).floor().max(0.0) as usize).min(INSIDE_LINES);
        let fits_inside = inner >= MIN_LABEL_ROOM && lines_inside >= 1;
        let width = if title.is_empty() { 0.0 } else { card_text::text_width(title, text::XS, window, cx) * 1.05 };
        // A whole title reads better under the card than cut inside it.
        let whole_inside = fits_inside && !card_text::wrap_title(title, inner, text::XS, weight::MEDIUM, lines_inside, window, cx).clamped;
        if !title.is_empty() && !has_picture && !whole_inside {
            // Outside the card, where it covers no other card and no name
            // already placed: under it, then above it, each at full width and
            // then narrower in more lines, so neighbors' titles share the room.
            let narrow = (w + space::S).max(MIN_LABEL_ROOM);
            let shapes = [(width.min(BELOW_WIDTH), BELOW_LINES), (width.min(narrow), NARROW_LINES)];
            let spot = [true, false].into_iter().flat_map(|below| shapes.map(|shape| (below, shape))).find_map(|(below, (width, max_lines))| {
                let wrapped = card_text::wrap_title(title, width, text::XS, weight::MEDIUM, max_lines, window, cx);
                let height = text::XS.line * wrapped.lines.len() as f32;
                let y = if below { b.origin.y + b.size.height + px(space::XXS) } else { b.origin.y - px(space::XXS + height) };
                let spot = Bounds::new(point(b.origin.x + b.size.width / 2. - px(width / 2.), y), gpui::size(px(width), px(height)));
                let clear = !taken.iter().chain(occupied.iter().filter(|o| **o != b)).any(|o| o.intersects(&spot));
                clear.then_some((spot, wrapped))
            });
            if let Some((spot, wrapped)) = spot {
                taken.push(spot);
                marks.push(
                    title_lines(mark, &wrapped)
                        .debug_selector(|| format!("far-label {}", far.node.title))
                        .left(spot.origin.x)
                        .top(spot.origin.y)
                        .w(spot.size.width)
                        .text_center()
                        // On the page, not on a card: the page's ink.
                        .text_color(c.page_text)
                        .into_any_element(),
                );
                continue;
            }
        }
        if !title.is_empty() && fits_inside {
            // Over a picture the title sits on a chip of the card surface at
            // the bottom, so the picture keeps its top; alone it wraps from
            // the top, cut where it runs out of lines.
            let label = mark
                .debug_selector(|| format!("far-label {}", far.node.title))
                .left(b.origin.x + px(inset))
                .max_w(px(inner))
                .text_style(text::XS)
                .font_weight(weight::MEDIUM)
                .text_color(c.neutral_10);
            let label = if has_picture {
                label
                    .bottom(window.viewport_size().height - b.origin.y - b.size.height + px(inset))
                    .px(len(space::XXS))
                    .rounded(len(style::RADII.xs))
                    .bg(c.popup)
                    // One line, so the chip leaves the picture showing.
                    .truncate()
            } else {
                let wrapped = card_text::wrap_title(title, inner, text::XS, weight::MEDIUM, lines_inside, window, cx);
                marks.push(title_lines(label.top(b.origin.y + px(inset)).w(px(inner)), &wrapped).into_any_element());
                continue;
            };
            marks.push(label.child(far.node.title.clone()).into_any_element());
            continue;
        }
        if has_picture {
            continue;
        }
        let Some(path) = kind_icon(&far.node.kind) else { continue };
        let side = (w.min(h) * ICON_SHARE).min(ICON_MAX);
        if side < ICON_MIN {
            continue;
        }
        marks.push(
            mark.debug_selector(|| format!("far-icon {}", far.node.id.0))
                .left(b.origin.x + b.size.width / 2. - px(side / 2.))
                .top(b.origin.y + b.size.height / 2. - px(side / 2.))
                .child(svg().path(path).size(px(side)).text_color(c.neutral_6))
                .into_any_element(),
        );
    }
    marks
}

/// A far title's lines, the last one ellipsized when the title runs on.
fn title_lines(el: Div, title: &card_text::Title) -> Div {
    let last = title.lines.len().saturating_sub(1);
    el.text_style(text::XS).font_weight(weight::MEDIUM).children(title.lines.iter().enumerate().map(|(i, line)| {
        div().whitespace_nowrap().when(title.clamped && i == last, |el| el.truncate()).child(line.text.clone())
    }))
}

/// The icon that tells a card's kind when nothing else on it can.
fn kind_icon(kind: &NodeKind) -> Option<&'static str> {
    match kind {
        NodeKind::Note => Some(ICON_NOTE),
        NodeKind::Link { .. } => Some(ICON_LINK),
        NodeKind::Image { .. } => Some(ICON_IMAGE),
        NodeKind::File { .. } => Some(ICON_FILE),
        NodeKind::Group | NodeKind::Shape { .. } => None,
    }
}

/// Whether a card keeps a picture when the canvas is too far out to read it.
pub fn far_picture(node: &Node) -> bool {
    match &node.kind {
        NodeKind::Note => node.cover.is_some(),
        kind => matches!(kind::shot(kind), Some(Shot::Ready { .. })),
    }
}

/// A card's picture as it stays when the canvas is too far out to read the
/// card: the image over the whole card, a page's capture from its top, a
/// file's thumbnail whole, a note's cover over its top. It lies under the
/// content, which fades out over it.
fn far_face(t: &Parts, c: &Colors) -> Option<Div> {
    let face = div().absolute().top_0().left_0().size_full().overflow_hidden().rounded(len(style::RADII.card));
    let picture = match &t.node.kind {
        NodeKind::Note => {
            let path = t.node.cover.clone()?;
            img(path).w_full().h(len(t.layout.preview.min(t.node.rect.h))).object_fit(ObjectFit::Cover).into_any_element()
        }
        NodeKind::Image { shot: Shot::Ready { path, .. }, .. } => img(path.clone()).size_full().object_fit(ObjectFit::Cover).into_any_element(),
        NodeKind::Link { shot: Shot::Ready { path, aspect }, .. } => {
            img(path.clone()).flex_none().w_full().h(len(t.node.rect.w / aspect)).into_any_element()
        }
        NodeKind::File { shot: Shot::Ready { path, .. }, .. } => {
            return Some(face.p(len(space::S)).bg(c.neutral_3).child(img(path.clone()).size_full()));
        }
        _ => return None,
    };
    Some(face.child(picture))
}

/// Renders a node into `bounds` (screen pixels). Must be placed inside a
/// `Zoomed` element: everything within the card is sized in rems.
///
/// The card is the theme's Preview card surface: popup fill, radius M,
/// elevation M, and no visible edge (the theme's border widths are zero).
/// Selection keeps its own ring in the focus color.
///
/// Text and the picture's height come pre-computed from `layout`, so nothing
/// rewraps or resizes while zooming.
pub fn render(
    node: &Node,
    bounds: Bounds<Pixels>,
    chrome: Chrome,
    editor: Option<&Editor>,
    layout: &CardLayout,
    cx: &mut Context<Canvas>,
) -> AnyElement {
    let c = style::colors(cx);
    let lit = chrome.selected || chrome.target;
    let placed = div()
        .absolute()
        .left(bounds.origin.x)
        .top(bounds.origin.y)
        .w(bounds.size.width)
        .h(bounds.size.height)
        .rounded(len(style::RADII.card))
        .text_style(text::S)
        .text_color(c.neutral_10)
        .when(chrome.dimmed, |el| el.opacity(style::DIM_OPACITY))
        // A card Claude just made fades in, already under its mist.
        .when_some(chrome.mist().map(|m| m.appear).filter(|a| *a < 1.0), |el, appear| {
            el.opacity(appear * if chrome.dimmed { style::DIM_OPACITY } else { 1.0 })
        });
    let t = Parts { node, editor, layout, hide_title: chrome.hide_title, mark_fades: chrome.mist().is_some_and(|m| !m.still) };
    // An open editor always shows; anything else follows the zoom.
    let detail = if editor.is_some() { 1.0 } else { chrome.detail };
    if node.kind == NodeKind::Group {
        let frame = group_frame(placed, lit, detail, &t, &c);
        return glowing(frame, &chrome, Vec::new(), &c);
    }
    if let NodeKind::Shape { form } = node.kind {
        return crate::shape::render(node, form, bounds, &chrome, editor, &c);
    }

    // Out of the spotlight the whole card is see-through, and a shadow would
    // show through its face as a smudge.
    let mut shadows = if chrome.dimmed { vec![style::ring_hairline(&c)] } else { style::shadow_card(&c) };
    if lit {
        shadows.extend(style::selection_rings(&c));
    }
    let card = placed
        .flex()
        .flex_col()
        .overflow_hidden()
        .bg(if is_sticky(node) {
            style::sticky(node, &c)
        } else if node.kind == NodeKind::Note && node.color.is_some() {
            style::tint(style::hue_of(node), &c)
        } else {
            c.popup
        })
        .shadow(shadows.clone())
        // Clicks inside the editor belong to its inputs, not to the canvas gestures.
        .when(editor.is_some(), |el| el.occlude());
    // Far out, the picture stays: it tells the card apart where its text
    // cannot. The content fades in over it.
    let card = card.when(detail < 1.0, |el| el.children(far_face(&t, &c)));
    if detail <= 0.0 {
        return glowing(card, &chrome, shadows, &c);
    }
    let content = div().size_full().flex().flex_col().when(detail < 1.0, |el| el.opacity(detail));
    let content = match &node.kind {
        NodeKind::Group | NodeKind::Shape { .. } => unreachable!("a group and a shape are drawn above"),
        NodeKind::Note => content.children(cover_view(&t)).child(text_section(&t, &c, cx).flex_1()),
        NodeKind::Link { url, shot } => {
            let failed = matches!(shot, Shot::Failed { .. });
            let picture = link_preview(url, shot, &t, &c);
            let separated = picture.is_some();
            content.children(picture).child(footer(&t, link_row(&t, url, failed, &c, cx), separated, &c, cx))
        }
        NodeKind::Image { shot, .. } => {
            let caption = caption(&t, &c);
            content.child(image_view(shot, caption.is_some(), &t, &c, cx)).children(caption)
        }
        NodeKind::File { path, shot } => {
            let preview = if chrome.missing { gone(path, &t, &c) } else { file_preview(shot, &t, &c) };
            content.child(preview).child(footer(&t, file_row(&t, path, chrome.missing, &c, cx), true, &c, cx))
        }
    };
    glowing(card.child(content), &chrome, shadows, &c)
}

/// A note with only a title: it is drawn as a pastel sticky.
fn is_sticky(node: &Node) -> bool {
    node.kind == NodeKind::Note && node.body.trim().is_empty() && node.cover.is_none()
}

/// Whether a node is drawn in a color of its own rather than on the card surface.
pub fn is_colored(node: &Node) -> bool {
    is_sticky(node) || node.color.is_some() || matches!(node.kind, NodeKind::Shape { .. })
}

/// Claude is reading this card: a glow in the selection color pulses around
/// it. Claude just changed it: the same glow, steady, at the strength the
/// canvas gives. A shadow, so it sits outside the card where the selection
/// ring cannot cover it, shifts no layout and takes no presses. `base` is the
/// card's own shadows, which the animation must restate.
pub(crate) fn glowing(el: Div, chrome: &Chrome, mut base: Vec<BoxShadow>, c: &Colors) -> AnyElement {
    let el = el.when_some(chrome.mist(), |el, mist| el.child(bruma::view(mist, c)));
    let color = c.color_1;
    let glow = move |opacity: f32| BoxShadow {
        color: color.opacity(opacity),
        offset: point(px(0.), px(0.)),
        blur_radius: px(space::M),
        spread_radius: px(READING_GLOW_SPREAD),
        inset: false,
    };
    if chrome.reading {
        return el
            .with_animation("reading", motion::pulse(), move |el, t| {
                let mut shadows = base.clone();
                shadows.push(glow(glow_opacity(true, 0.0, t)));
                el.shadow(shadows)
            })
            .into_any_element();
    }
    if chrome.fresh.glow() > 0.0 {
        base.push(glow(glow_opacity(false, chrome.fresh.glow(), 0.0)));
    }
    el.shadow(base).into_any_element()
}

/// How strong the glow is: while Claude reads, along the pulse at `t`; once it
/// has changed the card, `fresh` of the steady strength.
pub(crate) fn glow_opacity(reading: bool, fresh: f32, t: f32) -> f32 {
    if reading { READING_GLOW_MIN + (READING_GLOW_MAX - READING_GLOW_MIN) * t } else { READING_GLOW_MAX * fresh }
}

const READING_GLOW_MIN: f32 = 0.15;
const READING_GLOW_MAX: f32 = 0.6;
const READING_GLOW_SPREAD: f32 = 3.0;

/// A note's cover, edge to edge above its title: the layout gave it the
/// card's width at the picture's own shape, or a band of it for a tall one.
fn cover_view(t: &Parts) -> Option<gpui::Img> {
    let path = t.node.cover.as_ref().filter(|_| t.layout.preview > 0.0)?;
    Some(img(path.clone()).flex_none().w_full().h(len(t.layout.preview)).object_fit(ObjectFit::Cover).rounded_t(len(style::RADII.card)))
}

/// How strongly the page's text color shades a group's area.
const GROUP_FILL: f32 = 0.05;

/// A group: a shaded area of the page with its name in a header strip. No
/// elevation, so the cards it holds stay the surfaces. The selection ring is
/// the area's own edge, because a shadow would fill it.
fn group_frame(placed: Div, lit: bool, detail: f32, t: &Parts, c: &Colors) -> Div {
    let header = div().h(len(GROUP_HEADER)).flex().items_center().when(detail < 1.0, |el| el.opacity(detail));
    let header = match t.editor {
        // Only the name takes clicks while it is edited; the frame's body stays canvas.
        Some(editor) => header.px(len(space::XXS)).occlude().child(title_input(
            editor,
            t.layout.title.style,
            t.layout.title.weight,
        )),
        // On the page, not on a card: the page's ink.
        None => header
            .px(len(space::M))
            .child(title_view(&t.layout.title, t.node, c).min_w_0().text_color(c.page_text)),
    };
    // The edge is always there, so selecting moves nothing inside.
    placed
        .bg(c.page_text.opacity(GROUP_FILL))
        .border_2()
        .border_color(if lit { c.color_1 } else { gpui::transparent_black() })
        .child(header)
}

struct Parts<'a> {
    node: &'a Node,
    editor: Option<&'a Editor>,
    layout: &'a CardLayout,
    hide_title: bool,
    /// Claude just wrote the card: its mark fades in.
    mark_fades: bool,
}

fn title_input(editor: &Editor, style: TextStyle, face: FontWeight) -> Input {
    // Text style goes on the input itself: it sets its own size.
    Input::new(&editor.title).appearance(false).text_style(style).font_weight(face)
}

fn text_section(t: &Parts, c: &Colors, cx: &mut Context<Canvas>) -> Div {
    let section = div().min_h_0().flex().flex_col();
    let Some(editor) = t.editor else {
        return section
            .p(len(space::M))
            .gap(len(space::XS))
            .child(title_row(t, c).when(t.hide_title, |el| el.opacity(0.)))
            .when(t.layout.body.height > 0.0, |el| el.child(body_view(t, c, cx)));
    };
    // The inline editor keeps its inputs chrome-less so the card does not
    // change shape when editing starts; only its typography follows the theme.
    let has_body = CardKind::of(&t.node.kind).has_body();
    // Over a body, the title starts where the blocks' text does: past their grip gutter.
    let title = title_input(editor, text::M, weight::MEDIUM);
    section
        .p(len(space::XXS))
        .child(div().flex_none().when(has_body, |el| el.pl(len(space::XS + space::XXS))).child(title))
        .when(has_body, |el| el.child(div().flex_1().min_h(len(64.)).child(editor.body.clone())))
}

/// The title, with the badge on its first line: Claude's mark, then the body's task progress.
fn title_row(t: &Parts, c: &Colors) -> Div {
    let title = title_view(&t.layout.title, t.node, c);
    let marked = card_text::shows_mark(t.node.origin, CardKind::of(&t.node.kind));
    if !marked && t.layout.progress.is_none() {
        return title;
    }
    let badge = div()
        .flex_none()
        .h(len(t.layout.title.style.line))
        .flex()
        .items_center()
        .gap(len(space::XS))
        .whitespace_nowrap()
        .text_style(PROGRESS)
        .font_weight(weight::REGULAR)
        .text_color(c.neutral_7)
        .when(marked, |el| el.child(claude_mark(t, c)))
        .when_some(t.layout.progress, |el, progress| el.child(progress.label()));
    div().flex_none().flex().items_start().gap(len(space::XS)).child(title.flex_1().min_w_0()).child(badge)
}

/// Claude's mark: its sparkle and its name, in its color. It fades in while
/// the card is fresh, so a card Claude just wrote introduces itself.
fn claude_mark(t: &Parts, c: &Colors) -> AnyElement {
    let color = bruma::mark_color(c);
    let mark = div()
        .flex_none()
        .flex()
        .items_center()
        .gap(len(card_text::MARK_GAP))
        .font_weight(card_text::MARK_WEIGHT)
        .text_color(color)
        .child(svg().path(style::ICON_SPARKLE).flex_none().size(len(PROGRESS.size)).text_color(color))
        .child(card_text::MARK_NAME);
    if !t.mark_fades {
        return mark.into_any_element();
    }
    let fade = gpui::Animation::new(bruma::MARK_FADE).with_easing(gpui::ease_out_quint());
    mark.with_animation(ElementId::from(SharedString::from(format!("claude-mark {}", t.node.id.0))), fade, |el, t| el.opacity(t)).into_any_element()
}

fn title_view(title: &Title, node: &Node, c: &Colors) -> Div {
    let last = title.lines.len().saturating_sub(1);
    let style = title.style;
    div()
        .flex_none()
        .text_style(style)
        .font_weight(title.weight)
        .when(node.title.trim().is_empty(), |el| el.text_color(c.neutral_7))
        .children(title.lines.iter().enumerate().map(|(i, line)| {
            visual_line(line, style, c).when(title.clamped && i == last, |el| el.truncate())
        }))
}

fn body_view(t: &Parts, c: &Colors, cx: &mut Context<Canvas>) -> Div {
    let body = &t.layout.body;
    let mono = cx.theme().mono_font_family.clone();
    let fills = body.code_boxes.iter().map(|code| {
        div()
            .absolute()
            .left_0()
            .right_0()
            .top(len(code.top))
            .h(len(code.height))
            .rounded(len(style::RADII.s))
            .bg(c.neutral_3)
            .when_some(code.lang.clone(), |el, lang| {
                el.child(
                    div()
                        .absolute()
                        .top(len(CODE_PAD))
                        .right(len(CODE_PAD))
                        .text_style(card_text::CODE)
                        .text_color(c.neutral_7)
                        .child(lang),
                )
            })
    });
    // Sized outright: an img with only a width takes its file's pixel height
    // and floats inside it.
    let pictures = body.images.iter().map(|picture| {
        img(std::path::PathBuf::from(picture.path.as_ref()))
            .absolute()
            .left_0()
            .top(len(picture.top))
            .w(len(picture.width))
            .h(len(picture.height))
            .rounded(len(style::RADII.s))
    });
    // Text that ran out fades away; a picture is always shown whole.
    let fade = body
        .lines
        .last()
        .filter(|last| body.clipped && last.top + last.style().line >= body.height - 0.5)
        .map(|last| last.style().line);
    let lines: Vec<Div> = body
        .lines
        .iter()
        .map(|l| {
            let marker = l.line.marker.map(|m| marker_view(m, l.line.indent, &t.node.id, c, cx));
            visual_line(&l.line, l.style(), c)
                .absolute()
                .left_0()
                .right_0()
                .top(len(l.top))
                .when(l.code, |el| el.text_style(card_text::CODE).font_family(mono.clone()))
                .when(l.heading, |el| el.font_weight(card_text::HEADING_WEIGHT).text_color(c.neutral_10))
                .children(marker)
        })
        .collect();
    div()
        .relative()
        .flex_none()
        .h(len(body.height))
        .text_style(text::S)
        .text_color(c.neutral_8)
        .children(fills)
        .children(pictures)
        .children(lines)
        .when_some(fade, |el, fade| {
            // Over the last line.
            el.child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(len(body.height - fade))
                    .h(len(fade))
                    .bg(linear_gradient(
                        180.,
                        linear_color_stop(c.popup.opacity(0.), 0.),
                        linear_color_stop(c.popup, 1.),
                    )),
            )
        })
}

/// One pre-broken line. It never wraps; the size is inherited from the zoomed
/// parent, so only the glyphs scale.
fn visual_line(line: &Line, style: TextStyle, c: &Colors) -> Div {
    div()
        .relative()
        .flex_none()
        .h(len(style.line))
        .whitespace_nowrap()
        .pl(len(line.indent))
        .child(StyledText::new(line.text.clone()).with_highlights(highlights(line, c)))
}

/// What hangs in the gutter left of a list item's first line.
fn marker_view(
    marker: Marker,
    indent: f32,
    node: &NodeId,
    c: &Colors,
    cx: &mut Context<Canvas>,
) -> AnyElement {
    // On the item's first line: without a top it would sit where it falls in
    // flow, under the line's text.
    let gutter = div().absolute().top_0().left(len(indent - card_text::marker_gutter(marker)));
    match marker {
        Marker::Bullet => gutter.child("•").into_any_element(),
        Marker::Number(n) => gutter.child(format!("{n}.")).into_any_element(),
        Marker::Task { index, checked } => {
            let id = node.clone();
            gutter
                .top(len((text::S.line - CHECKBOX) / 2.0))
                .child(checkbox((SharedString::from(node.0.clone()), index), checked, c).on_click(cx.listener(
                    move |canvas, _, window, cx| canvas.toggle_task(&id, index, window, cx),
                )))
                .into_any_element()
        }
    }
}

/// A round checkbox sized to a line of body text: a 2px neutral-5 outline
/// (neutral-6 on hover); checked fills with color-1 and shows the mark at 70%
/// in the color on it.
pub fn checkbox(id: impl Into<ElementId>, checked: bool, c: &Colors) -> gpui::Stateful<Div> {
    let hover = c.neutral_6;
    div()
        .id(id)
        .size(len(CHECKBOX))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .cursor_pointer()
        // A press on the box must not select or drag the card.
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .map(|el| {
            if checked {
                el.bg(c.color_1).child(
                    svg().path(ICON_CHECK).size(len(CHECKBOX * 0.7)).text_color(c.on_color_1),
                )
            } else {
                el.border_2().border_color(c.neutral_5).hover(move |el| el.border_color(hover))
            }
        })
}

fn highlights(line: &Line, c: &Colors) -> Vec<(Range<usize>, HighlightStyle)> {
    let mut at = 0;
    let mut out = Vec::new();
    for (len, marks) in &line.runs {
        let range = at..at + len;
        at += len;
        if *marks == Marks::default() {
            continue;
        }
        let mut h = HighlightStyle::default();
        if marks.strong {
            h.font_weight = Some(weight::HEAVY);
        }
        if marks.emphasis {
            h.font_style = Some(FontStyle::Italic);
        }
        if marks.code {
            h.background_color = Some(c.neutral_3);
        }
        if marks.link {
            h.color = Some(c.accent_ink);
        }
        out.push((range, h));
    }
    out
}

/// The picture area of a card, before its content. Rounded like the card:
/// GPUI clips children to the card's rectangle, not its corners.
fn frame(c: &Colors) -> Div {
    div().w_full().overflow_hidden().rounded_t(len(style::RADII.card)).bg(c.neutral_3)
}

/// A frame holding a short status instead of a picture.
fn message(frame: Div, c: &Colors) -> Div {
    frame
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(len(space::XS))
        .p(len(space::S))
        .text_style(text::XS)
        .text_color(c.neutral_7)
}

/// What went wrong with a capture, said for a person: a headline, what to
/// do about it, and the raw error only when there is no plain way to say it.
#[derive(Debug, PartialEq)]
pub struct Trouble {
    pub headline: &'static str,
    pub hint: &'static str,
    pub detail: Option<String>,
}

/// Reads the worker's error. A link is a page, anything else a download.
pub fn trouble(error: &str, page: bool) -> Trouble {
    let known = |headline, hint| Trouble { headline, hint, detail: None };
    let has = |code: &str| error.contains(code);
    if has("ERR_NAME_NOT_RESOLVED") {
        known("Couldn't find this site", "Check the address, or retry once you're online.")
    } else if has("ERR_INTERNET_DISCONNECTED") || has("ERR_NETWORK_CHANGED") {
        known("You're offline", "Retry once you're connected.")
    } else if has("ERR_CONNECTION_REFUSED") || has("ERR_CONNECTION_RESET") || has("ERR_CONNECTION_TIMED_OUT") || has("ERR_TIMED_OUT") {
        known("The site didn't answer", "It may be down. Retry in a while.")
    } else if has("ERR_CERT_") || has("ERR_SSL_") {
        known("The site's security check failed", "Its certificate isn't valid, so it wasn't opened.")
    } else if has("no Chrome/Chromium found") {
        known("Capturing pages needs Chrome", "Install Chrome, or set BRAIN_CHROME to a Chromium browser.")
    } else if has("tweet unavailable") {
        known("Couldn't load this post", "It may be deleted or private. Retry in a while.")
    } else if has("not a PDF") {
        known("This PDF couldn't be read", "The site sent something else. Open it in the browser.")
    } else if has("not a supported image type") || has("not a readable image") {
        known("This link isn't an image", "Paste it as a link to keep the page instead.")
    } else if page {
        Trouble { headline: "Couldn't capture this page", hint: "Retry, or open it in the browser.", detail: Some(error.to_owned()) }
    } else {
        Trouble { headline: "Couldn't download this image", hint: "Retry, or check the link.", detail: Some(error.to_owned()) }
    }
}

/// A calm, centered account of a failed capture. The error color is kept
/// for the icon: the card still works and a retry often fixes it.
fn failure(trouble: Trouble, c: &Colors) -> Div {
    div()
        .w_full()
        .flex()
        .flex_col()
        .items_center()
        .gap(len(space::XXS))
        .text_center()
        .child(svg().path(ICON_WARNING_CIRCLE).flex_none().size(len(space::L)).mb(len(space::XXS)).text_color(c.error))
        .child(div().text_style(text::S).font_weight(weight::MEDIUM).text_color(c.neutral_10).child(trouble.headline))
        .child(div().w_full().line_clamp(2).text_color(c.neutral_7).child(trouble.hint))
        .children(trouble.detail.map(|detail| div().w_full().truncate().text_color(c.neutral_6).child(detail)))
}

/// The size of the play button over a video's picture.
const PLAY_BADGE: f32 = space::L + space::M;

/// A video's picture is a still: a play button on it says so.
fn play_badge(height: gpui::Rems, c: &Colors) -> Div {
    div().absolute().top_0().left_0().w_full().h(height).flex().items_center().justify_center().child(
        div()
            .size(len(PLAY_BADGE))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .bg(c.popup)
            .shadow(style::shadow_m(c))
            .child(svg().path(ICON_PLAY).flex_none().size(len(space::M)).text_color(c.neutral_10)),
    )
}

/// A link's picture area. A link with no picture has none: its text is the card.
fn link_preview(url: &str, shot: &Shot, t: &Parts, c: &Colors) -> Option<Div> {
    let frame = frame(c).relative().flex_1().min_h(len(48.));
    Some(match shot {
        // Anchored top-left at the capture's own shape, so the page's header
        // stays visible when the card is taller than the picture.
        Shot::Ready { path, aspect } => {
            let height = len(t.node.rect.w / aspect);
            let video = matches!(Source::of(url), Source::YouTube { .. });
            frame
                .child(img(path.clone()).flex_none().w_full().h(height).rounded_t(len(style::RADII.card)))
                .when(video, |el| el.child(play_badge(height, c)))
        }
        Shot::Pending | Shot::Capturing => message(frame, c).child("Capturing page…"),
        Shot::NoPicture => return None,
        // Retry sits in the footer's action row: a themed button does not fit
        // beside the message in a default-sized card.
        Shot::Failed { error } => message(frame, c).child(failure(trouble(error, true), c)),
    })
}

fn image_view(shot: &Shot, captioned: bool, t: &Parts, c: &Colors, cx: &mut Context<Canvas>) -> Div {
    // With no caption under it the picture also takes the card's bottom corners.
    let bottom = len(if captioned { 0.0 } else { style::RADII.card });
    let frame = frame(c).flex_none().h(len(t.layout.preview)).rounded_b(bottom);
    match shot {
        Shot::Ready { path, .. } => frame.child(
            img(path.clone()).size_full().rounded_t(len(style::RADII.card)).rounded_b(bottom),
        ),
        Shot::Pending | Shot::Capturing | Shot::NoPicture => message(frame, c).child("Downloading image…"),
        Shot::Failed { error } => {
            let id = t.node.id.clone();
            message(frame, c).child(failure(trouble(error, false), c)).child(
                button("retry", "Retry", None, c).on_click(cx.listener(
                    move |canvas, _, window, cx| canvas.retry_capture(&id, window, cx),
                )),
            )
        }
    }
}

/// An image's title, under the picture. Absent when there is none.
fn caption(t: &Parts, c: &Colors) -> Option<Div> {
    let title = &t.layout.title;
    if let Some(editor) = t.editor {
        return Some(div().flex_none().p(len(space::XXS)).child(title_input(editor, title.style, title.weight)));
    }
    (!title.lines.is_empty()).then(|| {
        div()
            .flex_none()
            .px(len(space::M))
            .py(len(space::S))
            .text_color(c.neutral_8)
            .child(title_view(title, t.node, c))
    })
}

/// A file's Quick Look thumbnail, whole, on the frame. Without one (still
/// rendering, or a type Quick Look cannot draw) a file icon stands in.
fn file_preview(shot: &Shot, t: &Parts, c: &Colors) -> Div {
    let frame = frame(c).flex_none().h(len(t.layout.preview)).flex().items_center().justify_center();
    match shot {
        Shot::Ready { path, .. } => frame.p(len(space::S)).child(img(path.clone()).size_full()),
        Shot::Pending | Shot::Capturing | Shot::NoPicture | Shot::Failed { .. } => frame.child(
            svg().path(ICON_FILE).flex_none().size(len(2.0 * space::L)).text_color(c.neutral_6),
        ),
    }
}

/// In place of the picture of a file that moved: what happened, and the
/// folder it was in, named by its last part so a deep path still reads.
fn gone(path: &Path, t: &Parts, c: &Colors) -> Div {
    let folder = path.parent().and_then(Path::file_name).map(|name| name.to_string_lossy().into_owned());
    let was = folder.map(|name| format!("Was in {name}"));
    let trouble = Trouble { headline: "File not found", hint: "It was moved, renamed or deleted.", detail: was };
    message(frame(c).flex_none().h(len(t.layout.preview)), c).child(failure(trouble, c))
}

/// Under a link's or file's picture: a separator (when there is a picture to
/// separate from), the text, and `row`.
fn footer(t: &Parts, row: Div, separated: bool, c: &Colors, cx: &mut Context<Canvas>) -> Div {
    let editing_body = t.editor.is_some() && CardKind::of(&t.node.kind).has_body();
    div()
        .flex_none()
        .flex()
        .flex_col()
        .when(separated, |el| el.child(separator(c)))
        .child(text_section(t, c, cx).when(editing_body, |el| el.h(len(128.))))
        .child(row.px(len(space::M)).pb(len(space::M)))
}

fn footer_row(c: &Colors) -> Div {
    div()
        .min_h(len(HOST_ROW_HEIGHT))
        .flex()
        .items_center()
        .gap(len(space::XS))
        .text_style(text::XS)
        .text_color(c.neutral_7)
}

fn link_row(t: &Parts, url: &str, failed: bool, c: &Colors, cx: &mut Context<Canvas>) -> Div {
    let target = OpenTarget::Url(url.to_owned());
    let id = t.node.id.clone();
    footer_row(c)
        .when(t.node.pdf || Source::of(url) == Source::Pdf, |el| el.child(chip("PDF", c)))
        .child(div().flex_1().truncate().child(host_of(url).to_owned()))
        .when(failed, |el| {
            el.child(button("retry", "Retry", None, c).on_click(cx.listener(
                move |canvas, _, window, cx| canvas.retry_capture(&id, window, cx),
            )))
        })
        .child(open_button(target, c, cx))
}

/// The file's extension as a chip, then Open. A missing file offers to be
/// found instead.
fn file_row(t: &Parts, path: &Path, missing: bool, c: &Colors, cx: &mut Context<Canvas>) -> Div {
    let extension = path.extension().map(|e| e.to_string_lossy().to_uppercase());
    let row = footer_row(c).children(extension.map(|ext| chip(ext, c))).child(div().flex_1());
    if missing {
        let id = t.node.id.clone();
        row.child(button("locate", "Locate…", None, c).on_click(cx.listener(
            move |canvas, _, window, cx| canvas.locate_file(&id, window, cx),
        )))
    } else {
        row.child(open_button(OpenTarget::Path(path.to_owned()), c, cx))
    }
}

/// A small tag: a file's extension, or a link's kind. A long one gives way to
/// the button beside it.
fn chip(label: impl Into<SharedString>, c: &Colors) -> Div {
    div()
        .min_w_0()
        .truncate()
        .px(len(space::XS))
        .py(len(space::XXS))
        .rounded(len(style::RADII.xs))
        .bg(c.neutral_3)
        .font_weight(weight::MEDIUM)
        .text_color(c.neutral_8)
        .child(label.into())
}

fn open_button(target: OpenTarget, c: &Colors, cx: &mut Context<Canvas>) -> gpui::Stateful<Div> {
    button("open", "Open", Some(ICON_ARROW_UP_RIGHT), c)
        .on_click(cx.listener(move |_, _, _, cx| kind::open(&target, cx)))
}

/// The theme's horizontal Separator: an XXS-tall strip painting a 1px top edge.
fn separator(c: &Colors) -> Div {
    div().flex_none().h(len(space::XXS)).w_full().border_t_1().border_color(c.neutral_4)
}

/// The theme's secondary Button: neutral-3 fill (neutral-4-transparent on
/// hover), Body S medium label, S/L padding, radius S, XS gap. A press moves
/// it down by the theme's press distance.
fn button(
    id: &'static str,
    label: &'static str,
    icon: Option<&'static str>,
    c: &Colors,
) -> gpui::Stateful<Div> {
    let hover = style::transparent(c.neutral_4);
    div()
        .id(id)
        .relative()
        .flex_none()
        .flex()
        .items_center()
        .gap(len(space::XS))
        .px(len(space::L))
        .py(len(space::S))
        .rounded(len(style::RADII.s))
        .bg(c.neutral_3)
        .text_style(text::S)
        .font_weight(weight::MEDIUM)
        .text_color(c.neutral_10)
        .whitespace_nowrap()
        .cursor_pointer()
        .hover(move |el| el.bg(hover))
        .active(|el| el.top(len(1.)))
        // A press on a button must not start a node drag on the canvas.
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(label)
        .when_some(icon, |el, path| {
            el.child(
                svg().path(path).flex_none().size(len(text::S.size)).text_color(c.neutral_10),
            )
        })
}

pub fn host_of(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    rest.split(['/', '?', '#']).next().unwrap_or(rest)
}

/// The connect dot on the right edge and the resize grip in the bottom-right
/// corner. Drawn in screen pixels above the nodes so they keep a constant size
/// and the dot is not clipped by the card.
pub fn handles(bounds: Bounds<Pixels>, c: &Colors) -> impl IntoElement {
    let r = px(CONNECT_HANDLE_RADIUS);
    let grip = px(RESIZE_HANDLE);
    let right = bounds.origin.x + bounds.size.width;
    let bottom = bounds.origin.y + bounds.size.height;
    div()
        .child(
            div()
                .absolute()
                .left(right - r)
                .top(bounds.origin.y + bounds.size.height / 2. - r)
                .size(r * 2.)
                .rounded_full()
                .border_2()
                .border_color(c.neutral_1)
                .bg(c.color_1),
        )
        .child(
            div()
                .absolute()
                .left(right - grip + px(3.))
                .top(bottom - grip + px(3.))
                .size(grip - px(7.))
                .border_r_2()
                .border_b_2()
                .rounded_br(px(5.))
                .border_color(c.neutral_7),
        )
}

#[cfg(test)]
mod detail_tests {
    use super::*;

    #[test]
    fn content_shows_in_full_up_close_fades_between_and_is_gone_far_out() {
        assert_eq!(detail(1.0), 1.0);
        assert_eq!(detail(NEAR), 1.0);
        assert_eq!(detail(FAR), 0.0);
        assert_eq!(detail(0.1), 0.0);
        let mid = detail((FAR + NEAR) / 2.);
        assert!((mid - 0.5).abs() < 1e-4, "{mid}");
    }
}

#[cfg(test)]
mod tests {
    use super::host_of;

    #[test]
    fn host_strips_scheme_path_and_query() {
        assert_eq!(host_of("https://docs.rs/gpui/latest?x=1"), "docs.rs");
        assert_eq!(host_of("http://example.com"), "example.com");
        assert_eq!(host_of("example.com#top"), "example.com");
    }
}

#[cfg(test)]
mod trouble_tests {
    use super::{Trouble, trouble};

    #[test]
    fn known_chrome_errors_read_as_plain_words_without_the_code() {
        let unresolved = trouble("page load failed: net::ERR_NAME_NOT_RESOLVED", true);
        assert_eq!(unresolved, Trouble {
            headline: "Couldn't find this site",
            hint: "Check the address, or retry once you're online.",
            detail: None,
        });
        assert_eq!(trouble("page load failed: net::ERR_INTERNET_DISCONNECTED", true).headline, "You're offline");
        assert_eq!(trouble("page load failed: net::ERR_CONNECTION_TIMED_OUT", true).headline, "The site didn't answer");
        assert_eq!(trouble("page load failed: net::ERR_CERT_DATE_INVALID", true).headline, "The site's security check failed");
        assert_eq!(trouble("no Chrome/Chromium found; set BRAIN_CHROME", true).headline, "Capturing pages needs Chrome");
        assert_eq!(trouble("not a supported image type", false).headline, "This link isn't an image");
        assert_eq!(trouble("tweet unavailable: http status 404", true).headline, "Couldn't load this post");
        assert_eq!(trouble("not a PDF", true).headline, "This PDF couldn't be read");
    }

    #[test]
    fn an_unknown_error_keeps_its_text_as_the_detail() {
        assert_eq!(trouble("chrome produced no screenshot (exit status: 9)", true), Trouble {
            headline: "Couldn't capture this page",
            hint: "Retry, or open it in the browser.",
            detail: Some("chrome produced no screenshot (exit status: 9)".to_owned()),
        });
        assert_eq!(trouble("http status 404", false).headline, "Couldn't download this image");
    }
}
