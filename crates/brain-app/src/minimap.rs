//! The minimap: the whole board in the bottom-right corner, above the zoom
//! controls, with the part the window shows framed in color-1. Pressing on it
//! glides the camera there; dragging steers it.

use crate::node_view;
use crate::camera::{Camera, World, union};
use crate::style::{self, Colors, len, space};
use crate::toolbar::GROUP_HEIGHT;
use brain_core::{Node, NodeKind, Rect};
use gpui::{
    App, Bounds, CursorStyle, Global, Hsla, IntoElement, ParentElement as _, Pixels, Point, Size, Styled as _, canvas,
    div, fill, point, px, size,
};
use std::path::PathBuf;

/// The minimap's box, about the window's own shape.
const WIDTH: f32 = 200.;
const HEIGHT: f32 = 128.;
/// Its distance from the window's bottom edge: XS over the view controls,
/// whose switch shows and hides it.
const BOTTOM: f32 = space::S + GROUP_HEIGHT + space::XS;
/// Clear space between the box's edge and the board drawn in it.
const INSET: f32 = space::XS;
/// The framed view never shrinks below this on the map, so it stays findable
/// however far in the camera is.
const MIN_VIEW: f32 = 6.;

/// Where the minimap sits and how it draws the world: through its own camera,
/// so `map = world * zoom + offset` like the canvas.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Map {
    pub frame: Bounds<Pixels>,
    camera: Camera,
}

impl Map {
    /// Fits `content` and the world rect the window `shows` into the box in
    /// the corner of `viewport`, centered.
    pub fn new(content: Rect, shows: Rect, viewport: Size<Pixels>) -> Self {
        let frame = Bounds::new(
            point(
                viewport.width - px(WIDTH + space::S),
                viewport.height - px(BOTTOM + HEIGHT),
            ),
            size(px(WIDTH), px(HEIGHT)),
        );
        let all = union(content, shows);
        let zoom = ((WIDTH - INSET * 2.) / all.w).min((HEIGHT - INSET * 2.) / all.h);
        let mut camera = Camera { offset: point(px(0.), px(0.)), zoom };
        camera.center_on(all, frame.size);
        camera.offset += frame.origin;
        Self { frame, camera }
    }

    pub fn contains(self, p: Point<Pixels>) -> bool {
        self.frame.contains(&p)
    }

    /// The world point drawn at `p` on the map.
    pub fn to_world(self, p: Point<Pixels>) -> World {
        self.camera.to_world(p)
    }

    fn to_map(self, r: Rect) -> Bounds<Pixels> {
        self.camera.rect_to_screen(r)
    }
}

/// The world rect `camera` shows in `viewport`.
pub fn shown(camera: Camera, viewport: Size<Pixels>) -> Rect {
    let origin = camera.to_world(point(px(0.), px(0.)));
    Rect {
        x: origin.x,
        y: origin.y,
        w: f32::from(viewport.width) / camera.zoom,
        h: f32::from(viewport.height) / camera.zoom,
    }
}

/// `camera` moved to show `p` in the middle of `viewport`, at the same zoom.
pub fn centered(mut camera: Camera, p: World, viewport: Size<Pixels>) -> Camera {
    camera.center_on(Rect { x: p.x, y: p.y, w: 0., h: 0. }, viewport);
    camera
}

/// The minimap: groups as shaded areas, cards as blocks in their own color
/// (gray for the uncolored, color-1 for the selected),
/// and the view as a color-1 frame. `steering` keeps the closed hand while a drag is on.
pub fn render(
    map: Map,
    nodes: &[Node],
    selected: impl Fn(&Node) -> bool,
    shows: Rect,
    steering: bool,
    c: &Colors,
) -> impl IntoElement {
    let groups: Vec<Bounds<Pixels>> =
        nodes.iter().filter(|n| n.kind == NodeKind::Group).map(|n| map.to_map(n.rect)).collect();
    let cards: Vec<(Bounds<Pixels>, Hsla)> = nodes
        .iter()
        .filter(|n| n.kind != NodeKind::Group)
        .map(|n| {
            let color = if selected(n) {
                c.accent_ink
            } else if node_view::is_colored(n) {
                style::chip(style::hue_of(n))
            } else {
                c.neutral_5
            };
            (map.to_map(n.rect), color)
        })
        .collect();
    let view = {
        let b = map.to_map(shows);
        let grown = size(b.size.width.max(px(MIN_VIEW)), b.size.height.max(px(MIN_VIEW)));
        Bounds::centered_at(b.center(), grown)
    };
    let c = *c;
    let drawing = canvas(
        |_, _, _| {},
        move |_, _, window, _| {
            for frame in &groups {
                window.paint_quad(
                    fill(*frame, c.neutral_7.opacity(0.14)).corner_radii(px(2.)),
                );
            }
            for (card, color) in &cards {
                window.paint_quad(fill(*card, *color).corner_radii(px(1.5)));
            }
            window.paint_quad(gpui::quad(
                view,
                px(3.),
                gpui::transparent_black(),
                px(1.5),
                c.accent_ink,
                gpui::BorderStyle::Solid,
            ));
        },
    )
    .absolute()
    .size_full();
    // No listeners and no occlusion: the canvas takes presses here by position.
    div()
        .absolute()
        .left(map.frame.origin.x)
        .top(map.frame.origin.y)
        .w(map.frame.size.width)
        .h(map.frame.size.height)
        .overflow_hidden()
        .rounded(len(style::RADII.m))
        .bg(c.popup)
        .shadow(style::shadow_m(&c))
        .cursor(if steering { CursorStyle::ClosedHand } else { CursorStyle::PointingHand })
        .child(drawing)
}

struct Shown(bool);
impl Global for Shown {}

/// Whether the minimap is on; it is until it is turned off.
pub fn is_shown(cx: &App) -> bool {
    cx.try_global::<Shown>().is_none_or(|s| s.0)
}

/// Picks up whether the minimap was turned off last time.
pub fn load(cx: &mut App) {
    let saved = std::fs::read_to_string(file()).unwrap_or_default();
    cx.set_global(Shown(saved.trim() != "hidden"));
}

/// Turns the minimap on or off for this session only.
pub fn set_shown(on: bool, cx: &mut App) {
    cx.set_global(Shown(on));
}

/// Turns the minimap on or off and remembers it for the next launch.
pub fn toggle(cx: &mut App) {
    let on = !is_shown(cx);
    set_shown(on, cx);
    let saved = std::fs::create_dir_all(brain_core::data_dir())
        .and_then(|()| std::fs::write(file(), if on { "shown" } else { "hidden" }));
    if let Err(e) = saved {
        eprintln!("brain: saving the minimap setting to {}: {e}", file().display());
    }
}

/// Next to the theme file, so `BRAIN_HOME` keeps it apart too.
fn file() -> PathBuf {
    brain_core::data_dir().join("minimap")
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIEWPORT: Size<Pixels> = Size { width: px(1000.), height: px(800.) };

    #[test]
    fn the_map_sits_in_the_bottom_right_corner_above_the_bar() {
        let map = Map::new(Rect { x: 0., y: 0., w: 100., h: 100. }, Rect { x: 0., y: 0., w: 1000., h: 800. }, VIEWPORT);
        assert_eq!(map.frame.right(), px(1000. - space::S));
        assert_eq!(map.frame.bottom(), px(800. - BOTTOM));
    }

    #[test]
    fn the_board_and_the_view_both_fit_inside_the_inset() {
        let content = Rect { x: -2000., y: 500., w: 3000., h: 400. };
        let shows = Rect { x: 4000., y: 0., w: 1000., h: 800. };
        let map = Map::new(content, shows, VIEWPORT);
        let inner = Bounds::new(
            map.frame.origin + point(px(INSET - 0.01), px(INSET - 0.01)),
            size(px(WIDTH - INSET * 2. + 0.02), px(HEIGHT - INSET * 2. + 0.02)),
        );
        for r in [content, shows] {
            let b = map.to_map(r);
            assert!(inner.contains(&b.origin) && inner.contains(&b.bottom_right()), "{b:?} is outside {inner:?}");
        }
    }

    #[test]
    fn a_point_on_the_map_is_the_world_point_drawn_there() {
        let map = Map::new(Rect { x: 0., y: 0., w: 4000., h: 2000. }, Rect { x: 0., y: 0., w: 1000., h: 800. }, VIEWPORT);
        let drawn = map.to_map(Rect { x: 3000., y: 1500., w: 0., h: 0. }).origin;
        let back = map.to_world(drawn);
        assert!((back.x - 3000.).abs() < 0.01 && (back.y - 1500.).abs() < 0.01, "{back:?}");
    }

    #[test]
    fn centering_puts_the_point_in_the_middle_of_the_window_at_the_same_zoom() {
        let camera = Camera { offset: point(px(40.), px(-10.)), zoom: 0.5 };
        let moved = centered(camera, World { x: 2000., y: 300. }, VIEWPORT);
        assert_eq!(moved.zoom, 0.5);
        assert_eq!(moved.to_screen(World { x: 2000., y: 300. }), point(px(500.), px(400.)));
        let r = shown(moved, VIEWPORT);
        assert_eq!((r.w, r.h), (2000., 1600.));
    }
}
