//! The surface under the cards: a page tint and a pattern on it, picked
//! apart, as Apple Books picks a page and Freeform a grid. Sepia and Quiet,
//! after Books' page themes, color the page, cards, bars and text in one
//! hue. Blueprint and Mat color only the page and its lines, and bring an
//! accent that reads on it, since the system's blue would vanish on a blue
//! page. The pattern only marks the page. Corners stay the app's.
//!
//! Everything is drawn in world space, so it pans and zooms with the cards.

use crate::camera::Camera;
use crate::style::Colors;
use gpui::{App, Bounds, Global, Hsla, Pixels, Window, fill, point, px, rgb, size};
use std::path::PathBuf;

/// One grid cell, in world units.
pub const STEP: f32 = 24.0;

/// How strong a grid's lines are next to a dot: lines run the whole page,
/// so at a dot's strength they would cover it.
const FINE_LINE: f32 = 0.35;
const HEAVY_LINE: f32 = 0.7;
/// A heavy grid line every this many cells.
const HEAVY_EVERY: i64 = 4;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tint {
    Original,
    Sepia,
    Quiet,
    Blueprint,
    Mat,
}

impl Tint {
    pub const ALL: [Tint; 5] = [Tint::Original, Tint::Sepia, Tint::Quiet, Tint::Blueprint, Tint::Mat];

    pub fn label(self) -> &'static str {
        match self {
            Tint::Original => "Original",
            Tint::Sepia => "Sepia",
            Tint::Quiet => "Quiet",
            Tint::Blueprint => "Blueprint",
            Tint::Mat => "Mat",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Tint::Original => "original",
            Tint::Sepia => "sepia",
            Tint::Quiet => "quiet",
            Tint::Blueprint => "blueprint",
            Tint::Mat => "mat",
        }
    }

    /// How the tint dresses the theme in a mode.
    fn look(self, dark: bool) -> Look {
        match (self, dark) {
            (Tint::Original, _) => Look::Theme,
            (Tint::Sepia, false) => Look::Ramp(&SEPIA),
            (Tint::Sepia, true) => Look::Ramp(&ESPRESSO),
            (Tint::Quiet, false) => Look::Ramp(&PEARL),
            (Tint::Quiet, true) => Look::Ramp(&QUIET),
            // A diazo whiteprint: blue lines on pale paper.
            (Tint::Blueprint, false) => Look::Sheet(Sheet {
                page: 0xe8edfa,
                ink: 0x1d3fcf,
                grain: (0x1d3fcf, 0.6),
                accent: (0x1d3fcf, 0xffffff),
            }),
            (Tint::Blueprint, true) => Look::Sheet(Sheet {
                page: 0x1d3fcf,
                ink: 0xe8edff,
                grain: (0xffffff, 0.75),
                accent: (0xffd23f, 0x1a2560),
            }),
            // A pale gray mat with dark green-gray lines.
            (Tint::Mat, false) => Look::Sheet(Sheet {
                page: 0xdfe4df,
                ink: 0x3d5248,
                grain: (0x3d5248, 0.32),
                accent: (0x1f7a52, 0xffffff),
            }),
            (Tint::Mat, true) => Look::Sheet(Sheet {
                page: 0x24664c,
                ink: 0xedf7f0,
                grain: (0xe2f4e6, 0.42),
                accent: (0xf2c14e, 0x1f2a22),
            }),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pattern {
    None,
    Dots,
    Grid,
}

impl Pattern {
    pub const ALL: [Pattern; 3] = [Pattern::None, Pattern::Dots, Pattern::Grid];

    pub fn label(self) -> &'static str {
        match self {
            Pattern::None => "None",
            Pattern::Dots => "Dots",
            Pattern::Grid => "Grid",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Pattern::None => "none",
            Pattern::Dots => "dots",
            Pattern::Grid => "grid",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Backdrop {
    pub tint: Tint,
    pub pattern: Pattern,
}

impl Backdrop {
    pub const DEFAULT: Backdrop = Backdrop { tint: Tint::Original, pattern: Pattern::Dots };

    /// Dresses the theme in this backdrop's tint for the given mode.
    pub fn dress(self, c: &mut Colors, dark: bool) {
        match self.tint.look(dark) {
            Look::Theme => {}
            Look::Ramp(ramp) => ramp.dress(c),
            Look::Sheet(sheet) => sheet.dress(c),
        }
    }

    fn key(self) -> String {
        format!("{} {}", self.tint.key(), self.pattern.key())
    }

    /// A saved choice, including the single backdrops saved before tint and
    /// pattern were picked apart: a drawing surface keeps its tint, or the
    /// plain page, with a grid.
    fn parse(saved: &str) -> Backdrop {
        let with = |tint, pattern| Backdrop { tint, pattern };
        let saved = saved.trim();
        let legacy = match saved {
            "dots" => Some(with(Tint::Original, Pattern::Dots)),
            "sepia" => Some(with(Tint::Sepia, Pattern::Dots)),
            "quiet" => Some(with(Tint::Quiet, Pattern::Dots)),
            "blueprint" => Some(with(Tint::Blueprint, Pattern::Grid)),
            "mat" => Some(with(Tint::Mat, Pattern::Grid)),
            "drafting" => Some(with(Tint::Original, Pattern::Grid)),
            _ => None,
        };
        legacy
            .or_else(|| {
                let (tint, pattern) = saved.split_once(' ')?;
                Some(with(
                    Tint::ALL.into_iter().find(|t| t.key() == tint)?,
                    Pattern::ALL.into_iter().find(|p| p.key() == pattern)?,
                ))
            })
            .unwrap_or(Backdrop::DEFAULT)
    }
}

enum Look {
    /// The theme's own page and neutrals.
    Theme,
    Ramp(&'static Ramp),
    Sheet(Sheet),
}

/// A drawing surface: its page, the ink and lines drawn on it, and an accent
/// that reads on it (3:1) with the text that reads on the accent (4.5:1).
/// The cards keep the theme's neutrals. Strokes are a color and an opacity.
struct Sheet {
    page: u32,
    ink: u32,
    grain: (u32, f32),
    accent: (u32, u32),
}

impl Sheet {
    fn dress(&self, c: &mut Colors) {
        c.canvas = hex(self.page);
        c.ink = hex(self.ink);
        c.grain = hex(self.grain.0).opacity(self.grain.1);
        c.color_1 = hex(self.accent.0);
        c.on_color_1 = hex(self.accent.1);
    }
}

/// A reading tint: the page and the whole neutral ramp in its hue, from the
/// page (lowest) to the text (highest).
struct Ramp {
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
    /// Connections, their labels and group frames: text, so 4.5:1 on the page.
    ink: u32,
    /// The pattern's marks.
    grain: u32,
}

impl Ramp {
    fn dress(&self, c: &mut Colors) {
        c.canvas = hex(self.page);
        c.neutral_1 = hex(self.surface);
        c.popup = hex(self.surface);
        c.neutral_3 = hex(self.neutral_3);
        c.neutral_4 = hex(self.neutral_4);
        c.neutral_5 = hex(self.neutral_5);
        c.neutral_6 = hex(self.neutral_6);
        c.neutral_7 = hex(self.neutral_7);
        c.neutral_8 = hex(self.neutral_8);
        c.neutral_10 = hex(self.text);
        c.ink = hex(self.ink);
        c.grain = hex(self.grain);
    }
}

/// Warm paper with brown ink.
const SEPIA: Ramp = Ramp {
    page: 0xefe4cc,
    surface: 0xf9f2e4,
    neutral_3: 0xe3d5b9,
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
const ESPRESSO: Ramp = Ramp {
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
const PEARL: Ramp = Ramp {
    page: 0xe4e4e2,
    surface: 0xf3f3f1,
    neutral_3: 0xd8d8d5,
    neutral_4: 0xcfcfcc,
    neutral_5: 0xbcbcb9,
    neutral_6: 0x9a9a97,
    neutral_7: 0x6c6c6a,
    neutral_8: 0x4f4f4e,
    text: 0x323232,
    ink: 0x626260,
    grain: 0xc6c6c3,
};

/// Soft graphite with gray, never white, text.
const QUIET: Ramp = Ramp {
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
    cx.try_global::<Chosen>().map_or(Backdrop::DEFAULT, |c| c.0)
}

/// Picks up the backdrop saved last time (Original with dots until one is picked).
pub fn load(cx: &mut App) {
    let saved = std::fs::read_to_string(file()).unwrap_or_default();
    cx.set_global(Chosen(Backdrop::parse(&saved)));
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
    match backdrop.pattern {
        Pattern::None => {}
        Pattern::Dots => dots(camera, bounds, c.grain, window),
        Pattern::Grid => ruled(camera, bounds, HEAVY_EVERY, c.grain.opacity(FINE_LINE), c.grain.opacity(HEAVY_LINE), window),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::style::{Accent, colors_for};
    use gpui_component::ThemeMode;

    fn contrast(a: Hsla, b: Hsla) -> f32 {
        let luminance = |c: Hsla| {
            let c = c.to_rgb();
            let linear = |v: f32| if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
            0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b)
        };
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    fn every_backdrop() -> impl Iterator<Item = Backdrop> {
        Tint::ALL.into_iter().flat_map(|tint| Pattern::ALL.into_iter().map(move |pattern| Backdrop { tint, pattern }))
    }

    #[test]
    fn every_backdrop_has_a_readable_accent_labels_and_cards() {
        let purple = Accent::from_preference(Some(5));
        for backdrop in every_backdrop() {
            for mode in [ThemeMode::Light, ThemeMode::Dark] {
                let c = colors_for(mode, backdrop, purple);
                if matches!(backdrop.tint, Tint::Original | Tint::Sepia | Tint::Quiet) {
                    assert_eq!(c.color_1, colors_for(mode, Backdrop::DEFAULT, purple).color_1, "{backdrop:?} {mode:?}");
                } else {
                    assert!(contrast(c.color_1, c.canvas) >= 3.0, "{backdrop:?} {mode:?} accent on its page");
                    assert!(contrast(c.on_color_1, c.color_1) >= 4.5, "{backdrop:?} {mode:?} text on its accent");
                }
                assert!(contrast(c.ink, c.canvas) >= 4.5, "{backdrop:?} {mode:?} connection labels on the page");
                assert!(contrast(c.neutral_10, c.popup) >= 4.5, "{backdrop:?} {mode:?} card text");
                // A field fill that melts into the page reads as no field.
                assert!(contrast(c.neutral_3, c.canvas) >= 1.05, "{backdrop:?} {mode:?} the search field on the page");
            }
        }
    }

    #[test]
    fn a_saved_choice_reads_back_and_old_backdrops_carry_over() {
        for backdrop in every_backdrop() {
            assert_eq!(Backdrop::parse(&backdrop.key()), backdrop);
        }
        let with = |tint, pattern| Backdrop { tint, pattern };
        assert_eq!(Backdrop::parse("dots"), with(Tint::Original, Pattern::Dots));
        assert_eq!(Backdrop::parse("sepia\n"), with(Tint::Sepia, Pattern::Dots));
        assert_eq!(Backdrop::parse("quiet"), with(Tint::Quiet, Pattern::Dots));
        assert_eq!(Backdrop::parse("blueprint"), with(Tint::Blueprint, Pattern::Grid));
        assert_eq!(Backdrop::parse("mat"), with(Tint::Mat, Pattern::Grid));
        assert_eq!(Backdrop::parse("drafting"), with(Tint::Original, Pattern::Grid));
        assert_eq!(Backdrop::parse(""), Backdrop::DEFAULT);
        assert_eq!(Backdrop::parse("sepia plaid"), Backdrop::DEFAULT);
    }
}
