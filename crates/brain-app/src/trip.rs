//! Following a `[[link]]` out of an open note: the page goes home, the camera
//! flies along the connection to the linked card, and that card opens.
//!
//! The link's own text goes along as one element, like a view transition's
//! shared element: there is exactly one copy of it on screen at every moment.
//! The link it left and the titles it heads for stay hidden until it lands.
//!
//! Storyboard, in ms after the click:
//!
//!      0  the page shrinks into its card (zen::CLOSE); the connection lights
//!         up; the link's text lifts off its line, which hides it
//!  0–680  the text flies to the linked card's title, following the camera,
//!         link → title color, size and weight
//!    200  the camera flies to the linked card (FLY), easing out of the zoom
//!         in mid-flight by up to MAX_DIP, more for a longer way
//!    680  the linked card grows into its page (zen::OPEN); the text rides
//!         the growing sheet to the page title's place
//!   1040  the page's title shows where the text is, and the text is gone (END)
//!
//! Time is read from `started` on every frame, so nothing here can drift.

use crate::camera::{Camera, World};
use crate::style::{motion, text, weight};
use crate::zen;
use brain_core::{NodeId, Rect};
use gpui::{Bounds, Pixels, Point, SharedString, Size, Task, point, px};
use std::time::{Duration, Instant};

/// When the camera sets off: once the page is home.
pub const FLY_AT: Duration = zen::CLOSE;
/// How long the camera is in the air.
pub const FLY: Duration = Duration::from_millis(480);
/// When the linked card starts to open.
pub const ARRIVE_AT: Duration = Duration::from_millis(680);

/// When the trip is over and the camera is the user's again.
pub const END: Duration = Duration::from_millis(680 + 360);

/// The most a flight zooms out at its middle, as a share of the zoom.
const MAX_DIP: f32 = 0.35;
/// A flight this many viewports long, or longer, dips the whole MAX_DIP.
const FULL_DIP_AT: f32 = 2.0;

pub struct Trip {
    pub from: NodeId,
    pub to: NodeId,
    started: Instant,
    leave: Camera,
    land: Camera,
    dip: f32,
    ghost: Option<Ghost>,
    _tasks: [Task<()>; 2],
}

/// The clicked link's text and where it sat on screen.
#[derive(Clone, Debug)]
pub struct Ghost {
    pub label: SharedString,
    pub from: Bounds<Pixels>,
}

/// Where and how a title-like line of text is drawn on screen. `tint` goes
/// from the link's color at 0 to the title's at 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub origin: Point<Pixels>,
    pub size: f32,
    pub line: f32,
    pub weight: f32,
    pub tint: f32,
}

impl Spot {
    pub fn toward(self, to: Spot, t: f32) -> Spot {
        let mix = |a: f32, b: f32| a + (b - a) * t;
        let at = |a: Pixels, b: Pixels| px(mix(f32::from(a), f32::from(b)));
        Spot {
            origin: point(at(self.origin.x, to.origin.x), at(self.origin.y, to.origin.y)),
            size: mix(self.size, to.size),
            line: mix(self.line, to.line),
            weight: mix(self.weight, to.weight),
            tint: mix(self.tint, to.tint),
        }
    }
}

impl Trip {
    /// A trip from the card at `from_rect` to the one at `to_rect`, keeping the zoom.
    pub fn new(
        (from, from_rect): (NodeId, Rect),
        (to, to_rect): (NodeId, Rect),
        ghost: Option<Ghost>,
        leave: Camera,
        viewport: Size<Pixels>,
        started: Instant,
        tasks: [Task<()>; 2],
    ) -> Self {
        let mut land = leave;
        land.center_on(to_rect, viewport, crate::tool_rail::INSET);
        let (a, b) = (from_rect.center(), to_rect.center());
        let way = (b.0 - a.0).hypot(b.1 - a.1) * leave.zoom;
        let span = f32::from(viewport.width).hypot(f32::from(viewport.height)).max(1.0);
        let dip = MAX_DIP * (way / span / FULL_DIP_AT).min(1.0);
        Self { from, to, started, leave, land, dip, ghost, _tasks: tasks }
    }

    /// Where the camera is at `now`: still, then in the air, then landed.
    pub fn camera(&self, now: Instant, viewport: Size<Pixels>) -> Camera {
        let since = now.saturating_duration_since(self.started);
        let t = (since.saturating_sub(FLY_AT).as_secs_f32() / FLY.as_secs_f32()).clamp(0.0, 1.0);
        if t == 0.0 {
            return self.leave;
        }
        if t == 1.0 {
            return self.land;
        }
        let s = motion::large(t);
        let center = |c: Camera| c.to_world(point(viewport.width / 2., viewport.height / 2.));
        let (a, b) = (center(self.leave), center(self.land));
        let at = World { x: a.x + (b.x - a.x) * s, y: a.y + (b.y - a.y) * s };
        let zoom = self.leave.zoom * (1.0 - self.dip * (std::f32::consts::PI * t).sin());
        let offset = point(
            viewport.width / 2. - gpui::px(at.x * zoom),
            viewport.height / 2. - gpui::px(at.y * zoom),
        );
        Camera { offset, zoom }
    }

    pub fn is_moving(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.started) < END
    }

    /// The flying text at `now`, heading for `target`, the linked node's
    /// title as drawn right now. It reaches it at ARRIVE_AT and rides it for
    /// as long as the trip lasts: ending the trip is what swaps it for the
    /// real title, so no frame shows neither.
    pub fn ghost(&self, now: Instant, target: Spot) -> Option<(SharedString, Spot)> {
        let ghost = self.ghost.as_ref()?;
        let since = now.saturating_duration_since(self.started);
        let lifted = Spot {
            origin: ghost.from.origin,
            size: text::S.size,
            line: text::S.line,
            weight: weight::REGULAR.0,
            tint: 0.0,
        };
        let t = motion::large((since.as_secs_f32() / ARRIVE_AT.as_secs_f32()).min(1.0));
        if t == 1.0 {
            // Whole pixels, as the title is drawn: text on a half pixel blurs.
            let origin = point(target.origin.x.round(), target.origin.y.round());
            return Some((ghost.label.clone(), Spot { origin, ..target }));
        }
        Some((ghost.label.clone(), lifted.toward(target, t)))
    }

    pub fn carries_text(&self) -> bool {
        self.ghost.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::px;

    const VIEW: Size<Pixels> = Size { width: px(1000.), height: px(800.) };
    const A: Rect = Rect { x: 0., y: 0., w: 200., h: 100. };
    const B: Rect = Rect { x: 3000., y: 0., w: 200., h: 100. };

    fn trip(started: Instant) -> Trip {
        let mut leave = Camera::default();
        leave.center_on(A, VIEW, 0.0);
        let ghost = Ghost { label: "B".into(), from: Bounds::new(point(px(40.), px(300.)), gpui::size(px(20.), px(22.))) };
        Trip::new((NodeId("a".into()), A), (NodeId("b".into()), B), Some(ghost), leave, VIEW, started, [Task::ready(()), Task::ready(())])
    }

    fn centered_x(c: Camera) -> f32 {
        c.to_world(point(px(500.), px(400.))).x
    }

    #[test]
    fn the_camera_waits_for_the_page_then_flies_out_and_back_in_and_lands_on_the_link() {
        let t0 = Instant::now();
        let trip = trip(t0);
        let at = |ms: u64| trip.camera(t0 + Duration::from_millis(ms), VIEW);

        assert_eq!(centered_x(at(100)), 100.0, "still on the page's card while it closes");
        let middle = at(200 + 240);
        assert!(centered_x(middle) > 100.0 && centered_x(middle) < 3100.0);
        assert!(middle.zoom < 0.7, "a long way zooms out in the air, to {}", middle.zoom);
        let landed = at(700);
        let landing = crate::tool_rail::INSET + (1000. - crate::tool_rail::INSET) / 2.;
        assert_eq!((landed.to_world(point(px(landing), px(400.))).x, landed.zoom), (3100.0, 1.0));
        assert!(trip.is_moving(t0 + ARRIVE_AT));
        assert!(!trip.is_moving(t0 + END));
    }

    #[test]
    fn the_link_text_leaves_its_line_reaches_a_moving_title_and_rides_it_until_the_end() {
        let t0 = Instant::now();
        let trip = trip(t0);
        let title = |x: f32| Spot { origin: point(px(x), px(100.)), size: 17., line: 26., weight: 500., tint: 1. };
        let at = |ms: u64, target: Spot| trip.ghost(t0 + Duration::from_millis(ms), target).unwrap().1;

        let lifted = at(0, title(900.));
        assert_eq!((lifted.origin, lifted.size, lifted.tint), (point(px(40.), px(300.)), text::S.size, 0.0));
        let between = at(300, title(900.));
        assert!(f32::from(between.origin.x) > 40.0 && f32::from(between.origin.x) < 900.0);
        assert_eq!(at(680, title(900.)), title(900.), "on the title when the page starts to open");
        assert_eq!(at(900, title(700.)), title(700.), "and it rides the title as the page grows");
        let late = trip.ghost(t0 + END + Duration::from_millis(30), title(700.4)).unwrap().1;
        assert_eq!(late.origin, point(px(700.), px(100.)), "until the trip ends, on whole pixels");
    }
}
