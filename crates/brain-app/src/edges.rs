use crate::camera::{Camera, World};
use brain_core::Rect;
use gpui::{Hsla, PathBuilder, Pixels, Point, Window, point, px};

/// A cubic bezier in world coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Curve {
    pub p0: World,
    pub c1: World,
    pub c2: World,
    pub p3: World,
}

const MIN_BEND: f32 = 40.0;
const ARROW: f32 = 9.0;

/// Leaves `from` and enters `to` through the facing sides, so the curve never
/// crosses either node's interior.
pub fn route(from: Rect, to: Rect) -> Curve {
    let (fx, fy) = from.center();
    let (tx, ty) = to.center();
    let (dx, dy) = (tx - fx, ty - fy);
    if dx.abs() >= dy.abs() {
        let s = if dx < 0.0 { -1.0 } else { 1.0 };
        let p0 = World { x: fx + s * from.w / 2.0, y: fy };
        let p3 = World { x: tx - s * to.w / 2.0, y: ty };
        let bend = ((p3.x - p0.x).abs() / 2.0).max(MIN_BEND);
        Curve {
            p0,
            c1: World { x: p0.x + s * bend, y: p0.y },
            c2: World { x: p3.x - s * bend, y: p3.y },
            p3,
        }
    } else {
        let s = if dy < 0.0 { -1.0 } else { 1.0 };
        let p0 = World { x: fx, y: fy + s * from.h / 2.0 };
        let p3 = World { x: tx, y: ty - s * to.h / 2.0 };
        let bend = ((p3.y - p0.y).abs() / 2.0).max(MIN_BEND);
        Curve {
            p0,
            c1: World { x: p0.x, y: p0.y + s * bend },
            c2: World { x: p3.x, y: p3.y - s * bend },
            p3,
        }
    }
}

impl Curve {
    pub fn midpoint(&self) -> World {
        let mid = |a: f32, b: f32, c: f32, d: f32| (a + 3.0 * b + 3.0 * c + d) / 8.0;
        World {
            x: mid(self.p0.x, self.c1.x, self.c2.x, self.p3.x),
            y: mid(self.p0.y, self.c1.y, self.c2.y, self.p3.y),
        }
    }

    pub fn paint(&self, camera: &Camera, color: Hsla, width: Pixels, window: &mut Window) {
        let [p0, c1, c2, p3] = [self.p0, self.c1, self.c2, self.p3].map(|p| camera.to_screen(p));
        let mut line = PathBuilder::stroke(width);
        line.move_to(p0);
        line.cubic_bezier_to(p3, c1, c2);
        if let Ok(path) = line.build() {
            window.paint_path(path, color);
        }

        let dir = unit(p3 - c2);
        let normal = point(-dir.y, dir.x);
        let size = ARROW * camera.zoom.clamp(0.5, 1.5);
        let base = p3 - scale(dir, size);
        let mut head = PathBuilder::fill();
        head.move_to(p3);
        head.line_to(base + scale(normal, size * 0.45));
        head.line_to(base - scale(normal, size * 0.45));
        head.close();
        if let Ok(path) = head.build() {
            window.paint_path(path, color);
        }
    }
}

fn unit(v: Point<Pixels>) -> Point<f32> {
    let (x, y) = (f32::from(v.x), f32::from(v.y));
    let len = (x * x + y * y).sqrt().max(f32::EPSILON);
    point(x / len, y / len)
}

fn scale(v: Point<f32>, by: f32) -> Point<Pixels> {
    point(px(v.x * by), px(v.y * by))
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: Rect = Rect { x: 0., y: 0., w: 100., h: 60. };

    #[test]
    fn side_by_side_nodes_connect_through_facing_vertical_sides() {
        let c = route(A, Rect { x: 300., y: 20., w: 100., h: 60. });
        assert_eq!(c.p0, World { x: 100., y: 30. });
        assert_eq!(c.p3, World { x: 300., y: 50. });
        assert_eq!(c.c1, World { x: 200., y: 30. });
        assert_eq!(c.c2, World { x: 200., y: 50. });
        assert_eq!(c.midpoint(), World { x: 200., y: 40. });
    }

    #[test]
    fn target_to_the_left_leaves_through_the_left_side() {
        let c = route(A, Rect { x: -300., y: 0., w: 100., h: 60. });
        assert_eq!(c.p0, World { x: 0., y: 30. });
        assert_eq!(c.p3, World { x: -200., y: 30. });
    }

    #[test]
    fn stacked_nodes_connect_bottom_to_top() {
        let c = route(A, Rect { x: 10., y: 200., w: 100., h: 60. });
        assert_eq!(c.p0, World { x: 50., y: 60. });
        assert_eq!(c.p3, World { x: 60., y: 200. });
        assert_eq!(c.c1, World { x: 50., y: 130. });
    }
}
