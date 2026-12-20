//! Zen mode: a note is edited as a page over the canvas, which recedes into paper, at 100% text
//! size whatever the camera zoom. The page grows out of the note's card and
//! shrinks back into it.
//!
//! The sheet stands in for the card: while zen is not closed the canvas does
//! not draw that card, so one object morphs and nothing is left behind.
//!
//! Storyboard, in `openness`. Closing plays it backward, from wherever it was.
//!
//!   0.00  the sheet lies on the card: card radius, selection ring on, and
//!         the card's own face on it, so the hand-off shows no seam
//!   0.25  ring gone (RING_FADE)
//!   0.50  the card's face gone; content starts fading in (CONTENT_FROM)
//!   1.00  the page: PAGE_RADIUS, backdrop at BACKDROP
//!
//! A page closed on a blank note (a stray double-click) is about to be thrown
//! away, so it does not go home. It stays where it is, with no ring at any
//! point, and fades out with the backdrop while it settles to DISCARD_SCALE
//! of its size about its own center. The note is deleted when that ends.

use crate::block_editor::BlockEditor;
use crate::canvas::Canvas;
use crate::style::{self, Typography as _, len, motion, space, text};
use crate::zoomed::zoomed;
use crate::{bottom_bar, top_bar};
use gpui::{
    AnyElement, Bounds, Context, Entity, InteractiveElement as _, IntoElement, MouseButton, ParentElement as _,
    Pixels, Size, Styled as _, Task, div, point, px, size,
};
use std::time::{Duration, Instant};

pub const OPEN: Duration = motion::LARGE;
/// Leaving is quicker than arriving.
pub const CLOSE: Duration = motion::SMALL;

/// How much of the canvas the backdrop covers at full openness: the grid and
/// the cards stay as ghosts under the page.
const BACKDROP: f32 = 0.92;

/// Where in the growth the selection ring has faded out.
const RING_FADE: f32 = 0.25;

/// How small a discarded sheet has become, about its center, once it has faded out.
const DISCARD_SCALE: f32 = 0.96;

/// Where in the growth the page's text starts to fade in.
const CONTENT_FROM: f32 = 0.5;

/// A comfortable line of body text, about 45 em, and the page's padding around it.
const PAGE_WIDTH: f32 = 45.0 * text::S.size + 2.0 * space::L;

/// The page's phase. Whose page it is and where its card sits are read from
/// the editor and the node on every frame, so neither can go stale here.
pub enum Zen {
    /// No page: nothing is edited, or the edit is drawn in its card.
    Closed,
    Opening { started: Instant, _settle: Task<()> },
    Open,
    /// The editor is already flushed. `from` is how open the page was when it
    /// began to close, so one closed mid-growth shrinks from where it stood.
    Closing { started: Instant, from: f32, exit: Exit, _settle: Task<()> },
}

/// Where a closing page goes, decided when it starts to close.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Exit {
    /// Shrinks into its card, which takes its selection ring back.
    Home,
    /// Fades where it stands: its note is about to be thrown away.
    Discard,
}

impl Zen {
    pub fn is_closed(&self) -> bool {
        matches!(self, Zen::Closed)
    }

    pub fn is_moving(&self) -> bool {
        matches!(self, Zen::Opening { .. } | Zen::Closing { .. })
    }

    /// From 0, the page lying on its card, to 1, the page at full size.
    pub fn openness(&self, now: Instant) -> f32 {
        match self {
            Zen::Closed => 0.0,
            Zen::Opening { started, .. } => eased(*started, now, OPEN),
            Zen::Open => 1.0,
            Zen::Closing { started, from, exit: Exit::Home, .. } => {
                from * (1.0 - eased(*started, now, CLOSE))
            }
            Zen::Closing { from, exit: Exit::Discard, .. } => *from,
        }
    }

    pub fn look(&self, now: Instant) -> Look {
        Look { openness: self.openness(now), presence: self.presence(now), ring: self.ring(now) }
    }

    /// How much of the sheet is left: 1 until a discarded page fades out to 0.
    pub fn presence(&self, now: Instant) -> f32 {
        match self {
            Zen::Closing { started, exit: Exit::Discard, .. } => 1.0 - eased(*started, now, CLOSE),
            _ => 1.0,
        }
    }

    /// The sheet's selection ring: the card's, fading out as the sheet grows.
    /// A page being thrown away never shows it.
    pub fn ring(&self, now: Instant) -> f32 {
        match self {
            Zen::Closing { exit: Exit::Discard, .. } => 0.0,
            _ => ring_alpha(self.openness(now)),
        }
    }
}

fn eased(started: Instant, now: Instant, over: Duration) -> f32 {
    let elapsed = now.saturating_duration_since(started);
    motion::large((elapsed.as_secs_f32() / over.as_secs_f32()).min(1.0))
}

/// Where the open page sits: centered, between the top bar's fade and the bottom bar.
pub fn page(viewport: Size<Pixels>) -> Bounds<Pixels> {
    let width = px(PAGE_WIDTH).min(viewport.width - px(2.0 * space::L)).max(px(0.));
    let top = px(top_bar::HEIGHT + space::L);
    let height = (viewport.height - top - px(bottom_bar::HEIGHT)).max(px(0.));
    // Whole pixels: text on a half pixel blurs.
    Bounds::new(point(((viewport.width - width) / 2.0).floor(), top), size(width, height))
}

/// The sheet `openness` of the way from `card` to the page.
pub fn sheet(card: Bounds<Pixels>, viewport: Size<Pixels>, openness: f32) -> Bounds<Pixels> {
    between(card, page(viewport), openness)
}

fn between(a: Bounds<Pixels>, b: Bounds<Pixels>, t: f32) -> Bounds<Pixels> {
    let mix = |a: Pixels, b: Pixels| a + (b - a) * t;
    Bounds::new(
        point(mix(a.origin.x, b.origin.x), mix(a.origin.y, b.origin.y)),
        size(mix(a.size.width, b.size.width), mix(a.size.height, b.size.height)),
    )
}

/// Whether the card's face still shows on the sheet at `openness`.
pub fn shows_face(openness: f32) -> bool {
    face_opacity(openness) > 0.0
}

/// The card's face on the sheet: whole on the card, gone where the page's
/// content starts to fade in.
fn face_opacity(openness: f32) -> f32 {
    (1.0 - openness / CONTENT_FROM).clamp(0.0, 1.0)
}

/// The selection ring's opacity: the card's, fading out as the sheet grows.
fn ring_alpha(openness: f32) -> f32 {
    (1.0 - openness / RING_FADE).clamp(0.0, 1.0)
}

/// How the sheet looks at one instant.
#[derive(Clone, Copy)]
pub struct Look {
    /// From 0, lying on the card, to 1, the full page.
    pub openness: f32,
    /// How much of the sheet is left: 1 until a discarded page fades out to 0.
    pub presence: f32,
    /// The opacity of the selection ring the sheet carries.
    pub ring: f32,
}

/// `sheet` shrunk about its center, to DISCARD_SCALE of its size when `presence` is 0.
fn receded(sheet: Bounds<Pixels>, presence: f32) -> Bounds<Pixels> {
    let scale = 1.0 - (1.0 - DISCARD_SCALE) * (1.0 - presence);
    let (width, height) = (sheet.size.width * scale, sheet.size.height * scale);
    let center = sheet.center();
    Bounds::new(point(center.x - width / 2.0, center.y - height / 2.0), size(width, height))
}

/// The backdrop and the page, `openness` of the way from `card` (the note's
/// card on screen, drawn at `zoom`) to the full page, looking as `look` says.
/// `face` is the card as the canvas draws it, at the sheet's top left: it
/// fades out as the page's content fades in, so neither end of the growth
/// pops from a blank sheet to a card full of text and pictures.
pub fn render(
    look: Look,
    card: Bounds<Pixels>,
    zoom: f32,
    face: Option<AnyElement>,
    body: &Entity<BlockEditor>,
    viewport: Size<Pixels>,
    cx: &mut Context<Canvas>,
) -> impl IntoElement + use<> {
    let Look { openness, presence, ring } = look;
    let c = style::colors(cx);
    let page = page(viewport);
    let sheet = receded(between(card, page, openness), presence);
    // Laid out at the page's full size and clipped by the growing sheet, so
    // the text does not rewrap on every frame. It fades in over the second half.
    let content = div()
        .absolute()
        .top_0()
        .left_0()
        .w(page.size.width)
        .h(page.size.height)
        // The page's padding is the editor's own, so a cover can reach the edges.
        .opacity(((openness - CONTENT_FROM) / (1.0 - CONTENT_FROM)).clamp(0.0, 1.0))
        .child(body.clone());
    let face = face.map(|face| {
        div()
            .absolute()
            .inset_0()
            .opacity(face_opacity(openness))
            .child(zoomed(px(style::BASE_REM * zoom), face))
    });
    let mut shadows = style::shadow_m(&c);
    if ring > 0.0 {
        shadows.insert(0, style::ring(c.color_1.opacity(ring)));
    }
    // The card's radius scales with the camera; the page's does not. The
    // page's is concentric with what sits in its corners (`PAGE_RADIUS`).
    let card = style::RADII.card * zoom;
    let corner = card + (crate::block_editor::PAGE_RADIUS - card) * openness;
    let sheet = div()
        .absolute()
        .left(sheet.origin.x)
        .top(sheet.origin.y)
        .w(sheet.size.width)
        .h(sheet.size.height)
        .overflow_hidden()
        .opacity(presence)
        .rounded(len(corner))
        .bg(c.popup)
        .shadow(shadows)
        .text_style(text::S)
        .text_color(c.neutral_10)
        // Presses on the page belong to its inputs, not to the backdrop under it.
        .occlude()
        .children(face)
        .child(content);
    div()
        .absolute()
        .inset_0()
        .bg(c.canvas.opacity(BACKDROP * openness * presence))
        // Nothing on the canvas takes the mouse while the page is up.
        .occlude()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|canvas, _, window, cx| canvas.leave_editing(window, cx)),
        )
        // The page is outside the zoomed canvas: its text is at the base size.
        .child(zoomed(px(style::BASE_REM), sheet))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_closed_mid_growth_shrinks_from_where_it_stood() {
        let started = Instant::now();
        let closing = Zen::Closing { started, from: 0.5, exit: Exit::Home, _settle: Task::ready(()) };
        assert_eq!(closing.openness(started), 0.5);
        assert_eq!(closing.openness(started + CLOSE), 0.0);
        let opening = Zen::Opening { started, _settle: Task::ready(()) };
        assert_eq!(opening.openness(started), 0.0);
        // The theme's Large curve covers most of the way early: ease-out.
        assert!((opening.openness(started + OPEN / 4) - 0.765).abs() < 0.001);
        assert_eq!(opening.openness(started + OPEN), 1.0);
    }

    #[test]
    fn the_card_face_hands_over_to_the_page_content_at_content_from() {
        assert_eq!(face_opacity(0.0), 1.0);
        assert_eq!(face_opacity(CONTENT_FROM / 2.0), 0.5);
        assert_eq!(face_opacity(CONTENT_FROM), 0.0);
        assert!(!shows_face(1.0));
    }

    #[test]
    fn the_ring_fades_over_the_first_quarter_of_the_growth() {
        assert_eq!(ring_alpha(0.0), 1.0);
        assert_eq!(ring_alpha(0.125), 0.5);
        assert_eq!(ring_alpha(0.25), 0.0);
        assert_eq!(ring_alpha(1.0), 0.0);
    }

    #[test]
    fn the_page_is_a_reading_column_between_the_bars_and_narrows_with_the_window() {
        assert_eq!(page(size(px(1920.), px(1080.))), Bounds::new(point(px(591.), px(83.)), size(px(737.), px(923.))));
        assert_eq!(page(size(px(500.), px(400.))), Bounds::new(point(px(31.), px(83.)), size(px(438.), px(243.))));
    }

    #[test]
    fn a_discarded_page_stays_put_fades_out_and_never_shows_the_ring() {
        let started = Instant::now();
        let discard = Zen::Closing { started, from: 0.1, exit: Exit::Discard, _settle: Task::ready(()) };
        let home = Zen::Closing { started, from: 0.1, exit: Exit::Home, _settle: Task::ready(()) };
        assert_eq!(discard.openness(started + CLOSE), 0.1, "it does not travel to the card");
        assert_eq!(discard.presence(started), 1.0);
        assert_eq!(discard.presence(started + CLOSE), 0.0);
        let midway = discard.presence(started + CLOSE / 2);
        assert!(0.0 < midway && midway < 0.5, "ease-out: {midway}");
        assert_eq!(discard.ring(started), 0.0);
        assert_eq!(discard.ring(started + CLOSE), 0.0);
        assert_eq!(home.presence(started + CLOSE / 2), 1.0);
        assert_eq!(home.ring(started), ring_alpha(0.1));
        assert_eq!(home.ring(started + CLOSE), 1.0, "a note that stays gets its ring back");
    }

    #[test]
    fn a_fading_sheet_shrinks_about_its_center() {
        let sheet = Bounds::new(point(px(100.), px(100.)), size(px(200.), px(100.)));
        let close = |a: Bounds<Pixels>, b: [f32; 4]| {
            let a = [a.origin.x, a.origin.y, a.size.width, a.size.height].map(f32::from);
            assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.001), "{a:?} vs {b:?}");
        };
        close(receded(sheet, 1.0), [100., 100., 200., 100.]);
        close(receded(sheet, 0.5), [102., 101., 196., 98.]);
        close(receded(sheet, 0.0), [104., 102., 192., 96.]);
    }
}
