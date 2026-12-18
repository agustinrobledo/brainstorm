use brain_core::Rect;
use gpui::{Bounds, Pixels, Point, Size, point, px, size};

/// A point in canvas (world) coordinates, the space node rects are stored in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct World {
    pub x: f32,
    pub y: f32,
}

pub const MIN_ZOOM: f32 = 0.1;
pub const MAX_ZOOM: f32 = 3.0;
const FIT_PADDING: f32 = 80.0;
/// Clear space kept around what `reveal` brings into view.
const REVEAL_MARGIN: f32 = 31.0;

/// The only place world and screen coordinates are converted:
/// `screen = world * zoom + offset`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub offset: Point<Pixels>,
    pub zoom: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self { offset: point(px(0.), px(0.)), zoom: 1.0 }
    }
}

impl Camera {
    pub fn to_screen(self, p: World) -> Point<Pixels> {
        point(px(p.x * self.zoom), px(p.y * self.zoom)) + self.offset
    }

    pub fn to_world(self, p: Point<Pixels>) -> World {
        let p = p - self.offset;
        World { x: f32::from(p.x) / self.zoom, y: f32::from(p.y) / self.zoom }
    }

    pub fn rect_to_screen(self, r: Rect) -> Bounds<Pixels> {
        Bounds::new(
            self.to_screen(World { x: r.x, y: r.y }),
            size(px(r.w * self.zoom), px(r.h * self.zoom)),
        )
    }

    pub fn pan(&mut self, delta: Point<Pixels>) {
        self.offset += delta;
    }

    /// Zooms by `factor`, keeping the world point under `anchor` fixed on screen.
    pub fn zoom_around(&mut self, anchor: Point<Pixels>, factor: f32) {
        let fixed = self.to_world(anchor);
        self.zoom = (self.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        self.offset += anchor - self.to_screen(fixed);
    }

    /// Frames every rect in the viewport, never zooming past 100%, clear of the
    /// `left` strip a rail covers.
    pub fn fit(&mut self, rects: impl IntoIterator<Item = Rect>, viewport: Size<Pixels>, left: f32) {
        let Some(all) = rects.into_iter().reduce(union) else {
            *self = Self::default();
            return;
        };
        let (vw, vh) = (f32::from(viewport.width) - left, f32::from(viewport.height));
        let zoom = ((vw - FIT_PADDING * 2.0) / all.w).min((vh - FIT_PADDING * 2.0) / all.h);
        self.zoom = zoom.clamp(MIN_ZOOM, 1.0);
        let (cx, cy) = all.center();
        self.offset = point(px(left + vw / 2. - cx * self.zoom), px(vh / 2. - cy * self.zoom));
    }

    /// Brings `r` fully into the part of the viewport that is not under the
    /// bars, `top` and `bottom` tall, nor the `inset` strip a rail covers on
    /// the left. Does nothing when it is already there.
    /// Otherwise it centers `r`, zooming out just enough to fit it, never in.
    /// Returns whether the camera moved.
    pub fn reveal(&mut self, r: Rect, viewport: Size<Pixels>, top: f32, bottom: f32, inset: f32) -> bool {
        let (vw, vh) = (f32::from(viewport.width), f32::from(viewport.height));
        let on_screen = self.rect_to_screen(r);
        let (left, right) = (f32::from(on_screen.left()), f32::from(on_screen.right()));
        let (above, below) = (f32::from(on_screen.top()), f32::from(on_screen.bottom()));
        if left >= inset && right <= vw && above >= top && below <= vh - bottom {
            return false;
        }
        let room_h = vh - top - bottom;
        let room_w = vw - inset;
        let fits = ((room_w - REVEAL_MARGIN * 2.0) / r.w).min((room_h - REVEAL_MARGIN * 2.0) / r.h);
        self.zoom = self.zoom.min(fits).clamp(MIN_ZOOM, MAX_ZOOM);
        let (cx, cy) = r.center();
        self.offset = point(px(inset + room_w / 2. - cx * self.zoom), px(top + room_h / 2. - cy * self.zoom));
        true
    }

    /// Centers `r` in the viewport past the `left` strip.
    pub fn center_on(&mut self, r: Rect, viewport: Size<Pixels>, left: f32) {
        let (cx, cy) = r.center();
        self.offset = point(
            px(left) + (viewport.width - px(left)) / 2. - px(cx * self.zoom),
            viewport.height / 2. - px(cy * self.zoom),
        );
    }
}

/// How long a glide takes to mostly arrive: the period of its spring.
const GLIDE_RESPONSE: f32 = 0.45;
/// A glide has landed once it is this close to its target and this slow, as
/// a share of the target's shown width: half a pixel on a 1000px window.
const GLIDE_REST: f32 = 0.0005;

/// A critically damped spring: it closes on `target` as fast as it can
/// without passing it, and moving `target` keeps its velocity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring {
    pub value: f32,
    pub velocity: f32,
    pub target: f32,
}

impl Spring {
    /// The spring `dt` seconds on. It is the exact solution, not an
    /// integration, so where it lands does not depend on the frame rate.
    pub fn step(self, dt: f32) -> Self {
        let w = std::f32::consts::TAU / GLIDE_RESPONSE;
        let off = self.value - self.target;
        let c = self.velocity + w * off;
        let decay = (-w * dt).exp();
        Self { value: self.target + (off + c * dt) * decay, velocity: (self.velocity - w * c * dt) * decay, ..self }
    }

    pub fn is_at_rest(self, epsilon: f32) -> bool {
        (self.value - self.target).abs() < epsilon && self.velocity.abs() < epsilon
    }
}

/// A camera on its way to `to`. It springs the world rect the viewport shows
/// (left, top and width), so the view slides and scales together instead of
/// swooping the way springing offset and zoom apart does. From rest the three
/// share one curve, so the shown rect moves in a straight line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flight {
    left: Spring,
    top: Spring,
    width: Spring,
    to: Camera,
}

impl Flight {
    pub fn new(from: Camera, to: Camera, viewport: Size<Pixels>) -> Self {
        let rest = |value| Spring { value, velocity: 0., target: value };
        let (left, top, width) = shown(from, viewport);
        let mut flight = Self { left: rest(left), top: rest(top), width: rest(width), to: from };
        flight.aim(to, viewport);
        flight
    }

    /// Sends the flight to `to` from where it is, at the speed it has.
    pub fn aim(&mut self, to: Camera, viewport: Size<Pixels>) {
        let (left, top, width) = shown(to, viewport);
        self.left.target = left;
        self.top.target = top;
        self.width.target = width;
        self.to = to;
    }

    pub fn step(self, dt: f32) -> Self {
        Self { left: self.left.step(dt), top: self.top.step(dt), width: self.width.step(dt), to: self.to }
    }

    pub fn has_landed(self) -> bool {
        let epsilon = GLIDE_REST * self.width.target;
        [self.left, self.top, self.width].iter().all(|s| s.is_at_rest(epsilon))
    }

    /// Where the camera is: exactly `to` once landed.
    pub fn camera(self, viewport: Size<Pixels>) -> Camera {
        if self.has_landed() {
            return self.to;
        }
        let zoom = f32::from(viewport.width) / self.width.value;
        Camera { offset: point(px(-self.left.value * zoom), px(-self.top.value * zoom)), zoom }
    }
}

/// The world rect `c` shows: its left, top and width.
fn shown(c: Camera, viewport: Size<Pixels>) -> (f32, f32, f32) {
    let origin = c.to_world(point(px(0.), px(0.)));
    (origin.x, origin.y, f32::from(viewport.width) / c.zoom)
}

pub fn union(a: Rect, b: Rect) -> Rect {
    let x = a.x.min(b.x);
    let y = a.y.min(b.y);
    Rect { x, y, w: (a.x + a.w).max(b.x + b.w) - x, h: (a.y + a.h).max(b.y + b.h) - y }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_keeps_the_anchor_point_fixed() {
        let mut cam = Camera { offset: point(px(30.), px(-10.)), zoom: 1.0 };
        let anchor = point(px(400.), px(300.));
        let before = cam.to_world(anchor);
        cam.zoom_around(anchor, 2.0);
        assert_eq!(cam.zoom, 2.0);
        assert_eq!(cam.to_world(anchor), before);
        assert_eq!(cam.to_screen(before), anchor);
    }

    fn spring_at(dt: f32, until: f32) -> Spring {
        let mut s = Spring { value: 0., velocity: 0., target: 1. };
        for _ in 0..(until / dt).round() as usize {
            s = s.step(dt);
        }
        s
    }

    #[test]
    fn a_spring_lands_on_its_target() {
        let s = spring_at(0.016, 1.0);
        assert!((s.value - 1.0).abs() < 1e-3, "{s:?}");
        assert!(s.is_at_rest(1e-2), "{s:?}");
    }

    #[test]
    fn a_spring_from_rest_never_passes_its_target() {
        let mut s = Spring { value: 0., velocity: 0., target: 1. };
        for _ in 0..200 {
            s = s.step(0.008);
            assert!(s.value <= 1.0 + 1e-6, "{s:?}");
        }
    }

    #[test]
    fn a_spring_is_in_the_same_place_at_any_frame_rate() {
        let fast = spring_at(0.008, 0.304);
        let slow = spring_at(0.016, 0.304);
        let once = spring_at(0.304, 0.304);
        assert!((slow.value - 0.9248).abs() < 1e-3, "{slow:?}");
        assert!((fast.value - slow.value).abs() < 1e-4, "{fast:?} {slow:?}");
        assert!((once.value - slow.value).abs() < 1e-4, "{once:?} {slow:?}");
    }

    #[test]
    fn retargeting_a_spring_keeps_its_velocity() {
        let mut s = spring_at(0.016, 0.096);
        let before = s.velocity;
        assert!((before - 4.899).abs() < 1e-2, "{s:?}");
        s.target = -2.0;
        assert_eq!(s.velocity, before);
        let next = s.step(0.002);
        assert!(next.value > s.value, "it keeps going the old way at first: {next:?}");
        assert!((next.velocity - 3.725).abs() < 1e-2, "and slows from where it was: {next:?}");
    }

    fn near(a: Camera, b: Camera) -> bool {
        (f32::from(a.offset.x) - f32::from(b.offset.x)).abs() < 0.01
            && (f32::from(a.offset.y) - f32::from(b.offset.y)).abs() < 0.01
            && (a.zoom - b.zoom).abs() < 1e-4
    }

    #[test]
    fn a_flight_starts_on_its_camera_and_lands_exactly_on_its_target() {
        let viewport = size(px(1000.), px(800.));
        let from = Camera { offset: point(px(-1500.), px(60.)), zoom: 1.0 };
        let to = Camera { offset: point(px(200.), px(100.)), zoom: 0.5 };
        let flight = Flight::new(from, to, viewport);
        assert!(near(flight.camera(viewport), from));
        assert!(!flight.has_landed());
        assert!(!flight.step(0.4).has_landed());
        let landed = flight.step(1.5);
        assert!(landed.has_landed());
        assert_eq!(landed.camera(viewport), to);
    }

    #[test]
    fn a_flight_slides_and_scales_the_shown_rect_together() {
        let viewport = size(px(1000.), px(800.));
        let from = Camera { offset: point(px(-1500.), px(60.)), zoom: 1.0 };
        let to = Camera { offset: point(px(200.), px(100.)), zoom: 0.5 };
        let mid = Flight::new(from, to, viewport).step(0.2);
        let (a, b, now) = (shown(from, viewport), shown(to, viewport), shown(mid.camera(viewport), viewport));
        let progress = |a: f32, b: f32, now: f32| (now - a) / (b - a);
        let s = progress(a.2, b.2, now.2);
        assert!((s - 0.7676).abs() < 1e-3, "{s}");
        assert!((progress(a.0, b.0, now.0) - s).abs() < 1e-4);
        assert!((progress(a.1, b.1, now.1) - s).abs() < 1e-4);
    }

    #[test]
    fn aiming_a_flight_mid_air_keeps_it_moving() {
        let viewport = size(px(1000.), px(800.));
        let to = Camera { offset: point(px(-2000.), px(0.)), zoom: 1.0 };
        let mut flight = Flight::new(Camera::default(), to, viewport).step(0.1);
        let x = |f: Flight| f32::from(f.camera(viewport).offset.x);
        let before = x(flight.step(0.002)) - x(flight);
        flight.aim(Camera { offset: point(px(-3000.), px(0.)), zoom: 1.0 }, viewport);
        let after = x(flight.step(0.002)) - x(flight);
        assert!(before < -10., "it was moving left: {before}");
        assert!((after - before).abs() < before.abs() * 0.05, "{before} then {after}");
    }

    #[test]
    fn zoom_is_clamped() {
        let mut cam = Camera::default();
        cam.zoom_around(point(px(0.), px(0.)), 100.0);
        assert_eq!(cam.zoom, MAX_ZOOM);
        cam.zoom_around(point(px(0.), px(0.)), 0.0001);
        assert_eq!(cam.zoom, MIN_ZOOM);
    }

    #[test]
    fn fit_centers_all_rects_and_zooms_out_to_show_them() {
        let mut cam = Camera::default();
        let rects = [
            Rect { x: 0., y: 0., w: 100., h: 100. },
            Rect { x: 1900., y: 900., w: 100., h: 100. },
        ];
        cam.fit(rects, size(px(1000.), px(800.)), 0.0);
        assert_eq!(cam.zoom, 0.42);
        assert_eq!(cam.to_screen(World { x: 1000., y: 500. }), point(px(500.), px(400.)));
    }

    #[test]
    fn fit_keeps_clear_of_the_left_strip() {
        let mut cam = Camera::default();
        let rects = [Rect { x: 0., y: 0., w: 100., h: 100. }, Rect { x: 1900., y: 900., w: 100., h: 100. }];
        cam.fit(rects, size(px(1000.), px(800.)), 100.0);
        assert!(f32::from(cam.rect_to_screen(rects[0]).left()) >= 100.0);
        assert!(f32::from(cam.rect_to_screen(rects[1]).right()) <= 1000.0);
    }

    #[test]
    fn reveal_leaves_a_camera_alone_when_the_rect_is_in_view() {
        let mut cam = Camera { offset: point(px(10.), px(20.)), zoom: 1.5 };
        let before = cam;
        let moved = cam.reveal(Rect { x: 100., y: 100., w: 200., h: 100. }, size(px(1000.), px(800.)), 60., 60., 0.);
        assert!(!moved);
        assert_eq!(cam, before);
    }

    #[test]
    fn reveal_moves_an_off_screen_rect_between_the_bars_at_the_same_zoom() {
        let mut cam = Camera::default();
        let r = Rect { x: 900., y: -200., w: 200., h: 100. };
        assert!(cam.reveal(r, size(px(1000.), px(800.)), 60., 60., 0.));
        assert_eq!(cam.zoom, 1.0);
        let on = cam.rect_to_screen(r);
        assert!(on.left() >= px(0.) && on.right() <= px(1000.));
        assert!(on.top() >= px(60.) && on.bottom() <= px(740.));
    }

    #[test]
    fn reveal_zooms_out_only_as_far_as_needed_and_never_in() {
        let mut cam = Camera { offset: point(px(0.), px(0.)), zoom: 0.5 };
        let small = Rect { x: 5000., y: 5000., w: 100., h: 100. };
        cam.reveal(small, size(px(1000.), px(800.)), 60., 60., 0.);
        assert_eq!(cam.zoom, 0.5, "a rect that fits keeps the zoom");

        let wide = Rect { x: 0., y: 0., w: 4000., h: 100. };
        let mut cam = Camera::default();
        cam.reveal(wide, size(px(1000.), px(800.)), 60., 60., 0.);
        let on = cam.rect_to_screen(wide);
        assert!(cam.zoom < 1.0 && on.left() >= px(0.) && on.right() <= px(1000.));
    }

    #[test]
    fn reveal_moves_a_rect_hidden_under_the_rail_to_its_right() {
        let mut cam = Camera::default();
        let r = Rect { x: 10., y: 300., w: 100., h: 100. };
        assert!(cam.reveal(r, size(px(1000.), px(800.)), 60., 60., 80.));
        assert!(cam.rect_to_screen(r).left() >= px(80.));
        let mut cam = Camera::default();
        assert!(!cam.reveal(Rect { x: 90., y: 300., w: 100., h: 100. }, size(px(1000.), px(800.)), 60., 60., 80.));
    }

    #[test]
    fn center_on_centers_past_the_left_strip() {
        let mut cam = Camera::default();
        cam.center_on(Rect { x: 0., y: 0., w: 100., h: 100. }, size(px(1000.), px(800.)), 100.);
        let on = cam.rect_to_screen(Rect { x: 0., y: 0., w: 100., h: 100. });
        assert_eq!(on.center().x, px(100. + 900. / 2.));
        assert_eq!(on.center().y, px(400.));
    }

    #[test]
    fn fit_with_no_nodes_resets() {
        let mut cam = Camera { offset: point(px(5.), px(5.)), zoom: 2.0 };
        cam.fit([], size(px(1000.), px(800.)), 0.0);
        assert_eq!(cam, Camera::default());
    }
}
