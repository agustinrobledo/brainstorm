//! The surface under the cards. Each backdrop has a light and a dark sheet;
//! Appearance picks which. Dots keep the theme's own neutrals. Sepia and Quiet
//! are reading tints after Apple Books' page themes: they tint the cards, bars
//! and text too. The rest are drawing surfaces: a blueprint (a whiteprint in
//! light), a cutting mat, drafting paper (a slate board in dark).
//!
//! Everything is drawn in world space, so it pans and zooms with the cards.

use crate::camera::Camera;
use crate::style::{Colors, RADII, Radii};
use gpui::{App, Bounds, Global, Hsla, PathBuilder, Pixels, Window, fill, point, px, rgb, size};
use std::path::PathBuf;

/// One grid cell, in world units.
pub const STEP: f32 = 24.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Backdrop {
    Dots,
    Sepia,
    Quiet,
    Blueprint,
    Mat,
    Drafting,
}

impl Backdrop {
    pub const ALL: [Backdrop; 6] =
        [Backdrop::Dots, Backdrop::Sepia, Backdrop::Quiet, Backdrop::Blueprint, Backdrop::Mat, Backdrop::Drafting];

    pub fn label(self) -> &'static str {
        match self {
            Backdrop::Dots => "Dots",
            Backdrop::Sepia => "Sepia",
            Backdrop::Quiet => "Quiet",
            Backdrop::Blueprint => "Blueprint",
            Backdrop::Mat => "Cutting mat",
            Backdrop::Drafting => "Drafting",
        }
    }

    /// Dresses the theme for this backdrop in the given mode: the canvas color
    /// (what the bars fade into and labels sit on), the ink for marks drawn on
    /// it, the pattern's two strokes and the corners. The reading tints also
    /// replace the whole neutral ramp.
    pub fn dress(self, c: &mut Colors, dark: bool) {
        c.radius = self.radii();
        let sheet = self.sheet(dark);
        if let Some(tint) = sheet.tint {
            tint.dress(c);
        }
        if let Some(page) = sheet.page {
            c.canvas = hex(page);
        }
        c.ink = hex(sheet.ink);
        c.grain = hex(sheet.grain.0).opacity(sheet.grain.1);
        c.rule = hex(sheet.rule.0).opacity(sheet.rule.1);
        // The accent can sit too close to the green mat's value; lifting it
        // toward white keeps selection rings and lit connections visible there.
        if self == Backdrop::Mat && dark {
            c.color_1 = c.color_1.blend(c.neutral_10.opacity(0.4));
        }
    }

    fn sheet(self, dark: bool) -> Sheet {
        match (self, dark) {
            // The theme's own page and gray dots (neutral-4).
            (Backdrop::Dots, false) => Sheet::plain(None, 0x6e737a, (0xe5e7eb, 1.)),
            (Backdrop::Dots, true) => Sheet::plain(None, 0x7e848a, (0x393e43, 1.)),
            (Backdrop::Sepia, false) => Sheet::tinted(&SEPIA),
            (Backdrop::Sepia, true) => Sheet::tinted(&ESPRESSO),
            (Backdrop::Quiet, false) => Sheet::tinted(&PEARL),
            (Backdrop::Quiet, true) => Sheet::tinted(&QUIET),
            // A diazo whiteprint: blue lines on pale paper.
            (Backdrop::Blueprint, false) => Sheet {
                page: Some(0xe8edfa),
                ink: 0x1d3fcf,
                grain: (0x1d3fcf, 0.22),
                rule: (0x1d3fcf, 0.6),
                tint: None,
            },
            (Backdrop::Blueprint, true) => Sheet {
                page: Some(0x1d3fcf),
                ink: 0xe8edff,
                grain: (0xffffff, 0.28),
                rule: (0xffffff, 0.75),
                tint: None,
            },
            // A pale gray mat with dark green-gray lines.
            (Backdrop::Mat, false) => Sheet {
                page: Some(0xdfe4df),
                ink: 0x3d5248,
                grain: (0x3d5248, 0.12),
                rule: (0x3d5248, 0.32),
                tint: None,
            },
            (Backdrop::Mat, true) => Sheet {
                page: Some(0x24664c),
                ink: 0xedf7f0,
                grain: (0xbfe3c9, 0.16),
                rule: (0xe2f4e6, 0.42),
                tint: None,
            },
            (Backdrop::Drafting, false) => Sheet {
                page: Some(0xf4f0e6),
                ink: 0x2f4f73,
                grain: (0x5d7fa3, 0.16),
                rule: (0x5d7fa3, 0.4),
                tint: None,
            },
            // A slate drafting board ruled in chalk.
            (Backdrop::Drafting, true) => Sheet {
                page: Some(0x26303a),
                ink: 0xd9cfb4,
                grain: (0xe6dcc0, 0.10),
                rule: (0xe6dcc0, 0.28),
                tint: None,
            },
        }
    }

    /// Soft corners for the reading tints, near-square ones for the drawing
    /// sheets, the mat in between.
    fn radii(self) -> Radii {
        match self {
            Backdrop::Dots => RADII,
            Backdrop::Sepia | Backdrop::Quiet => Radii { xs: 6.0, s: 10.0, m: 16.0 },
            Backdrop::Blueprint => Radii { xs: 1.0, s: 2.0, m: 3.0 },
            Backdrop::Mat => Radii { xs: 2.0, s: 4.0, m: 6.0 },
            Backdrop::Drafting => Radii { xs: 0.0, s: 1.0, m: 2.0 },
        }
    }

    fn key(self) -> &'static str {
        match self {
            Backdrop::Dots => "dots",
            Backdrop::Sepia => "sepia",
            Backdrop::Quiet => "quiet",
            Backdrop::Blueprint => "blueprint",
            Backdrop::Mat => "mat",
            Backdrop::Drafting => "drafting",
        }
    }
}

/// One mode of a backdrop. Strokes are a color and an opacity.
struct Sheet {
    /// `None` keeps the theme's own page (neutral-1).
    page: Option<u32>,
    /// Connections, their labels and group frames. Labels are text, so at
    /// least 4.5:1 on the page.
    ink: u32,
    /// Fine marks: dots, the fine grid, blueprint dashes.
    grain: (u32, f32),
    /// Heavy marks: major lines, crosses, the mat's guides.
    rule: (u32, f32),
    tint: Option<&'static Tint>,
}

impl Sheet {
    fn plain(page: Option<u32>, ink: u32, grain: (u32, f32)) -> Self {
        Sheet { page, ink, grain, rule: grain, tint: None }
    }

    fn tinted(tint: &'static Tint) -> Self {
        Sheet { page: Some(tint.page), ink: tint.ink, grain: (tint.grain, 1.), rule: (tint.grain, 1.), tint: Some(tint) }
    }
}

/// A reading tint: the page and the whole neutral ramp in its hue, from the
/// page (lowest) to the text (highest).
struct Tint {
    page: u32,
    /// Cards, toolbar groups and popovers.
    surface: u32,
    neutral_3: u32,
    neutral_4: u32,
    neutral_5: u32,
    neutral_6: u32,
    neutral_7: u32,
    neutral_8: u32,
    text: u32,
    ink: u32,
    grain: u32,
}

impl Tint {
    fn dress(&self, c: &mut Colors) {
        c.neutral_1 = hex(self.surface);
        c.popup = hex(self.surface);
        c.neutral_3 = hex(self.neutral_3);
        c.neutral_4 = hex(self.neutral_4);
        c.neutral_5 = hex(self.neutral_5);
        c.neutral_6 = hex(self.neutral_6);
        c.neutral_7 = hex(self.neutral_7);
        c.neutral_8 = hex(self.neutral_8);
        c.neutral_10 = hex(self.text);
    }
}

/// Warm paper with brown ink.
const SEPIA: Tint = Tint {
    page: 0xefe4cc,
    surface: 0xf9f2e4,
    neutral_3: 0xece0c8,
    neutral_4: 0xdfd0b2,
    neutral_5: 0xc8b693,
    neutral_6: 0xa38f72,
    neutral_7: 0x7b6950,
    neutral_8: 0x5a4a36,
    text: 0x3a2d1f,
    ink: 0x715f47,
    grain: 0xd3c29f,
};

/// Sepia at night: espresso with parchment text.
const ESPRESSO: Tint = Tint {
    page: 0x2a231b,
    surface: 0x362d23,
    neutral_3: 0x41372b,
    neutral_4: 0x4d4133,
    neutral_5: 0x5f5141,
    neutral_6: 0x7f6e58,
    neutral_7: 0xb19d81,
    neutral_8: 0xc9b698,
    text: 0xe4d4b9,
    ink: 0xa58f6f,
    grain: 0x43392c,
};

/// Quiet by day: soft pearl with graphite text.
const PEARL: Tint = Tint {
    page: 0xe4e4e2,
    surface: 0xf3f3f1,
    neutral_3: 0xe7e7e4,
    neutral_4: 0xd6d6d3,
    neutral_5: 0xbcbcb9,
    neutral_6: 0x9a9a97,
    neutral_7: 0x6c6c6a,
    neutral_8: 0x4f4f4e,
    text: 0x323232,
    ink: 0x626260,
    grain: 0xc6c6c3,
};

/// Soft graphite with gray, never white, text.
const QUIET: Tint = Tint {
    page: 0x343436,
    surface: 0x424245,
    neutral_3: 0x4d4d50,
    neutral_4: 0x59595c,
    neutral_5: 0x6b6b6f,
    neutral_6: 0x87878b,
    neutral_7: 0xafafb3,
    neutral_8: 0xbcbcbf,
    text: 0xd5d5d6,
    ink: 0xa2a2a6,
    grain: 0x4a4a4d,
};

fn hex(value: u32) -> Hsla {
    rgb(value).into()
}

struct Chosen(Backdrop);
impl Global for Chosen {}

pub fn chosen(cx: &App) -> Backdrop {
    cx.try_global::<Chosen>().map_or(Backdrop::Dots, |c| c.0)
}

/// Picks up the backdrop saved last time (Dots until one is picked).
pub fn load(cx: &mut App) {
    let saved = std::fs::read_to_string(file()).unwrap_or_default();
    let backdrop = Backdrop::ALL.into_iter().find(|b| b.key() == saved.trim()).unwrap_or(Backdrop::Dots);
    cx.set_global(Chosen(backdrop));
}

/// Picks a backdrop, dresses the theme in it and remembers it for the next
/// launch.
pub fn choose(backdrop: Backdrop, window: &mut Window, cx: &mut App) {
    cx.set_global(Chosen(backdrop));
    crate::style::resolve(window, cx);
    let saved = std::fs::create_dir_all(brain_core::data_dir()).and_then(|()| std::fs::write(file(), backdrop.key()));
    if let Err(e) = saved {
        eprintln!("brain: saving the backdrop to {}: {e}", file().display());
    }
}

/// Next to the appearance file, so `BRAIN_HOME` keeps it apart too.
fn file() -> PathBuf {
    brain_core::data_dir().join("backdrop")
}

/// Paints `backdrop` over `bounds` as `camera` sees it.
pub fn paint(backdrop: Backdrop, camera: &Camera, bounds: Bounds<Pixels>, c: &Colors, window: &mut Window) {
    window.paint_quad(fill(bounds, c.canvas));
    match backdrop {
        Backdrop::Dots | Backdrop::Sepia | Backdrop::Quiet => dots(camera, bounds, c.grain, window),
        Backdrop::Blueprint => blueprint(camera, bounds, c, window),
        Backdrop::Mat => mat(camera, bounds, c, window),
        Backdrop::Drafting => ruled(camera, bounds, 4, c.grain, c.rule, window),
    }
}

fn dots(camera: &Camera, bounds: Bounds<Pixels>, color: Hsla, window: &mut Window) {
    let mut step = STEP;
    // Zoomed far out, drop every other dot instead of drawing a solid haze.
    while step * camera.zoom < 14.0 {
        step *= 2.0;
    }
    let lines = Lines::new(camera, bounds, step);
    for (y, _) in lines.rows() {
        for (x, _) in lines.columns() {
            let dot = Bounds::new(point(px(x - 1.0), px(y - 1.0)), size(px(2.), px(2.)));
            window.paint_quad(fill(dot, color).corner_radii(px(1.)));
        }
    }
}

/// Dashed lines every two cells, a cross at every fourth.
fn blueprint(camera: &Camera, bounds: Bounds<Pixels>, c: &Colors, window: &mut Window) {
    let mut step = STEP * 2.;
    while step * camera.zoom < 20.0 {
        step *= 2.0;
    }
    let lines = Lines::new(camera, bounds, step);
    let dash = (4. * camera.zoom).max(2.);
    let period = dash * 2.;
    let mut grid = PathBuilder::stroke(px(1.)).dash_array(&[px(dash), px(dash)]);
    let (top, bottom) = lines.span_y();
    let (left, right) = lines.span_x();
    // Each line starts on a whole dash period from world 0, so the dashes
    // travel with the canvas instead of crawling along the lines.
    let anchored = |edge: f32, offset: f32| edge - (edge - offset).rem_euclid(period);
    for (x, _) in lines.columns() {
        grid.move_to(point(px(x), px(anchored(top, lines.offset_y))));
        grid.line_to(point(px(x), px(bottom)));
    }
    for (y, _) in lines.rows() {
        grid.move_to(point(px(anchored(left, lines.offset_x)), px(y)));
        grid.line_to(point(px(right), px(y)));
    }
    if let Ok(path) = grid.build() {
        window.paint_path(path, c.grain);
    }

    let arm = 5.;
    let mut crosses = PathBuilder::stroke(px(1.25));
    for (y, _) in lines.rows().filter(|(_, i)| i.rem_euclid(2) == 0) {
        for (x, _) in lines.columns().filter(|(_, i)| i.rem_euclid(2) == 0) {
            crosses.move_to(point(px(x - arm), px(y)));
            crosses.line_to(point(px(x + arm), px(y)));
            crosses.move_to(point(px(x), px(y - arm)));
            crosses.line_to(point(px(x), px(y + arm)));
        }
    }
    if let Ok(path) = crosses.build() {
        window.paint_path(path, c.rule);
    }
}

/// Self-healing mat: a fine grid every cell, a heavier one every five, and
/// 45° guides every twenty.
fn mat(camera: &Camera, bounds: Bounds<Pixels>, c: &Colors, window: &mut Window) {
    ruled(camera, bounds, 5, c.grain, c.rule, window);

    let gap = STEP * 20. * camera.zoom;
    let lines = Lines::new(camera, bounds, STEP);
    let (left, right) = lines.span_x();
    let (top, bottom) = lines.span_y();
    let mut guides = PathBuilder::stroke(px(1.));
    // In window space the guides are x − y = c and x + y = c, with c a whole
    // number of gaps from where world 0 lands. Only those crossing the bounds.
    let (ox, oy) = (lines.offset_x, lines.offset_y);
    let crossing = |base: f32, lo: f32, hi: f32| {
        let first = ((lo - base) / gap).ceil() as i64;
        let last = ((hi - base) / gap).floor() as i64;
        (first..=last).map(move |k| base + k as f32 * gap)
    };
    for k in crossing(ox - oy, left - bottom, right - top) {
        guides.move_to(point(px(top + k), px(top)));
        guides.line_to(point(px(bottom + k), px(bottom)));
    }
    for k in crossing(ox + oy, left + top, right + bottom) {
        guides.move_to(point(px(k - top), px(top)));
        guides.line_to(point(px(k - bottom), px(bottom)));
    }
    if let Ok(path) = guides.build() {
        // A third of the heavy lines: guides, not a second grid.
        window.paint_path(path, c.rule.opacity(c.rule.a / 3.));
    }
}

/// Solid 1px lines every cell, every `every`-th one heavier. The fine lines
/// drop out zoomed far out; the heavy ones thin out instead of crowding.
fn ruled(camera: &Camera, bounds: Bounds<Pixels>, every: i64, fine: Hsla, heavy: Hsla, window: &mut Window) {
    let lines = Lines::new(camera, bounds, STEP);
    let (left, right) = lines.span_x();
    let (top, bottom) = lines.span_y();
    let show_fine = STEP * camera.zoom >= 9.;
    let mut skip = every;
    while STEP * skip as f32 * camera.zoom < 24. {
        skip *= 2;
    }
    let mut line = |bounds: Bounds<Pixels>, i: i64| {
        if i.rem_euclid(skip) == 0 {
            window.paint_quad(fill(bounds, heavy));
        } else if show_fine && i.rem_euclid(every) != 0 {
            window.paint_quad(fill(bounds, fine));
        }
    };
    for (x, i) in lines.columns() {
        line(Bounds::new(point(px(x.round()), px(top)), size(px(1.), px(bottom - top))), i);
    }
    for (y, i) in lines.rows() {
        line(Bounds::new(point(px(left), px(y.round())), size(px(right - left), px(1.))), i);
    }
}

/// The grid lines a world-space grid of `step` puts inside `bounds`, as
/// window positions with each line's world index (stable as the canvas pans).
struct Lines {
    origin_x: f32,
    origin_y: f32,
    width: f32,
    height: f32,
    /// Where world 0 lands, in window coordinates.
    offset_x: f32,
    offset_y: f32,
    step: f32,
}

impl Lines {
    fn new(camera: &Camera, bounds: Bounds<Pixels>, step: f32) -> Self {
        let origin_x = f32::from(bounds.origin.x);
        let origin_y = f32::from(bounds.origin.y);
        Self {
            origin_x,
            origin_y,
            width: f32::from(bounds.size.width),
            height: f32::from(bounds.size.height),
            offset_x: origin_x + f32::from(camera.offset.x),
            offset_y: origin_y + f32::from(camera.offset.y),
            step: step * camera.zoom,
        }
    }

    fn span_x(&self) -> (f32, f32) {
        (self.origin_x, self.origin_x + self.width)
    }

    fn span_y(&self) -> (f32, f32) {
        (self.origin_y, self.origin_y + self.height)
    }

    fn columns(&self) -> impl Iterator<Item = (f32, i64)> + use<> {
        along(self.offset_x, self.step, self.span_x())
    }

    fn rows(&self) -> impl Iterator<Item = (f32, i64)> + use<> {
        along(self.offset_y, self.step, self.span_y())
    }
}

fn along(offset: f32, step: f32, (from, to): (f32, f32)) -> impl Iterator<Item = (f32, i64)> {
    let first = ((from - offset) / step).ceil() as i64;
    (first..).map(move |i| (offset + i as f32 * step, i)).take_while(move |(at, _)| *at <= to)
}
