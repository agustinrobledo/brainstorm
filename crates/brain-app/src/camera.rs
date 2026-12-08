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

    /// Frames every rect in the viewport, never zooming past 100%.
    pub fn fit(&mut self, rects: impl IntoIterator<Item = Rect>, viewport: Size<Pixels>) {
        let Some(all) = rects.into_iter().reduce(union) else {
            *self = Self::default();
            return;
        };
        let (vw, vh) = (f32::from(viewport.width), f32::from(viewport.height));
        let zoom = ((vw - FIT_PADDING * 2.0) / all.w).min((vh - FIT_PADDING * 2.0) / all.h);
        self.zoom = zoom.clamp(MIN_ZOOM, 1.0);
        self.center_on(all, viewport);
    }

    /// Brings `r` fully into the part of the viewport that is not under the
    /// bars, `top` and `bottom` tall. Does nothing when it is already there.
    /// Otherwise it centers `r`, zooming out just enough to fit it, never in.
    /// Returns whether the camera moved.
    pub fn reveal(&mut self, r: Rect, viewport: Size<Pixels>, top: f32, bottom: f32) -> bool {
        let (vw, vh) = (f32::from(viewport.width), f32::from(viewport.height));
        let on_screen = self.rect_to_screen(r);
        let (left, right) = (f32::from(on_screen.left()), f32::from(on_screen.right()));
        let (above, below) = (f32::from(on_screen.top()), f32::from(on_screen.bottom()));
        if left >= 0. && right <= vw && above >= top && below <= vh - bottom {
            return false;
        }
        let room_h = vh - top - bottom;
        let fits = ((vw - REVEAL_MARGIN * 2.0) / r.w).min((room_h - REVEAL_MARGIN * 2.0) / r.h);
        self.zoom = self.zoom.min(fits).clamp(MIN_ZOOM, MAX_ZOOM);
        let (cx, cy) = r.center();
        self.offset = point(px(vw / 2. - cx * self.zoom), px(top + room_h / 2. - cy * self.zoom));
        true
    }

    pub fn center_on(&mut self, r: Rect, viewport: Size<Pixels>) {
        let (cx, cy) = r.center();
        self.offset = point(
            viewport.width / 2. - px(cx * self.zoom),
            viewport.height / 2. - px(cy * self.zoom),
        );
    }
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
        cam.fit(rects, size(px(1000.), px(800.)));
        assert_eq!(cam.zoom, 0.42);
        assert_eq!(cam.to_screen(World { x: 1000., y: 500. }), point(px(500.), px(400.)));
    }

    #[test]
    fn reveal_leaves_a_camera_alone_when_the_rect_is_in_view() {
        let mut cam = Camera { offset: point(px(10.), px(20.)), zoom: 1.5 };
        let before = cam;
        let moved = cam.reveal(Rect { x: 100., y: 100., w: 200., h: 100. }, size(px(1000.), px(800.)), 60., 60.);
        assert!(!moved);
        assert_eq!(cam, before);
    }

    #[test]
    fn reveal_moves_an_off_screen_rect_between_the_bars_at_the_same_zoom() {
        let mut cam = Camera::default();
        let r = Rect { x: 900., y: -200., w: 200., h: 100. };
        assert!(cam.reveal(r, size(px(1000.), px(800.)), 60., 60.));
        assert_eq!(cam.zoom, 1.0);
        let on = cam.rect_to_screen(r);
        assert!(on.left() >= px(0.) && on.right() <= px(1000.));
        assert!(on.top() >= px(60.) && on.bottom() <= px(740.));
    }

    #[test]
    fn reveal_zooms_out_only_as_far_as_needed_and_never_in() {
        let mut cam = Camera { offset: point(px(0.), px(0.)), zoom: 0.5 };
        let small = Rect { x: 5000., y: 5000., w: 100., h: 100. };
        cam.reveal(small, size(px(1000.), px(800.)), 60., 60.);
        assert_eq!(cam.zoom, 0.5, "a rect that fits keeps the zoom");

        let wide = Rect { x: 0., y: 0., w: 4000., h: 100. };
        let mut cam = Camera::default();
        cam.reveal(wide, size(px(1000.), px(800.)), 60., 60.);
        let on = cam.rect_to_screen(wide);
        assert!(cam.zoom < 1.0 && on.left() >= px(0.) && on.right() <= px(1000.));
    }

    #[test]
    fn fit_with_no_nodes_resets() {
        let mut cam = Camera { offset: point(px(5.), px(5.)), zoom: 2.0 };
        cam.fit([], size(px(1000.), px(800.)));
        assert_eq!(cam, Camera::default());
    }
}
