//! The surface under the cards, in two independent choices. The dark theme
//! is the one palette the app wears in dark mode; Original, the light
//! theme, is `style::light`. Each theme lives in one mode only, so the table
//! below is the whole of "theme": Sepia is warm graphite all the way
//! through; Blueprint and Mat keep the app's blueprint blue and mat green
//! for the page and pin pale cards on it, with an accent that reads on the
//! page. The pattern, picked apart from the theme, only marks the page.
//! Corners stay the app's.
//!
//! Everything is drawn in world space, so it pans and zooms with the cards.

use crate::camera::Camera;
use crate::style::{Colors, oklch, transparent};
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

/// The theme worn in dark mode.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DarkTheme {
    Sepia,
    Blueprint,
    Mat,
}

/// Whether a theme's cards, bars and menus are darker or paler than its page.
#[derive(Clone, Copy, PartialEq)]
enum Cards {
    Dark,
    Light,
}

/// Everything a dark theme is made of. The neutrals follow from the hue,
/// chroma and surface lightness; the rest is chosen.
struct Palette {
    hue: f32,
    chroma: f32,
    surface: f32,
    cards: Cards,
    page: Hsla,
    /// Connections, their labels and group frames: text, so 4.5:1 on the
    /// page. The neutrals' own when `None`.
    ink: Option<Hsla>,
    /// The pattern's marks: the neutrals' own when `None`.
    grain: Option<Hsla>,
    /// An accent that reads on the page (3:1) and the text that reads on the
    /// accent (4.5:1).
    accent: (Hsla, Hsla),
    /// The accent where it sits on a card, when the page's accent is lost
    /// there: `None` keeps it.
    accent_ink: Option<Hsla>,
    /// Lightness and chroma of the pastel fills.
    sticky: (f32, f32),
    /// Lightness and chroma of Claude's color on this theme.
    claude: (f32, f32),
}

/// The neutral steps of a theme, from its surface to its text.
struct Neutrals {
    surface: Hsla,
    n3: Hsla,
    n4: Hsla,
    n5: Hsla,
    n6: Hsla,
    n7: Hsla,
    n8: Hsla,
    text: Hsla,
    ink: Hsla,
    grain: Hsla,
}

/// The ramp in one hue. Dark cards step up from the surface to light text;
/// light cards step down from it to dark text.
fn neutrals(cards: Cards, hue: f32, chroma: f32, surface: f32) -> Neutrals {
    let [n3, n4, n5, n6, n7, n8, text, ink, grain] = match cards {
        Cards::Dark => [
            surface + 0.04,
            surface + 0.08,
            surface + 0.15,
            surface + 0.28,
            (surface + 0.4).max(0.72),
            (surface + 0.5).max(0.82),
            0.94,
            0.7,
            surface + 0.06,
        ],
        Cards::Light => [0.95, 0.91, 0.83, 0.68, 0.53, 0.43, 0.26, 0.5, 0.85],
    };
    let at = |l: f32| oklch(l, chroma, hue);
    Neutrals {
        surface: at(surface),
        n3: at(n3),
        n4: at(n4),
        n5: at(n5),
        n6: at(n6),
        n7: at(n7),
        n8: at(n8),
        text: oklch(text, chroma * 0.6, hue),
        ink: at(ink),
        grain: at(grain),
    }
}

impl DarkTheme {
    pub const ALL: [DarkTheme; 3] = [DarkTheme::Sepia, DarkTheme::Blueprint, DarkTheme::Mat];

    pub fn label(self) -> &'static str {
        match self {
            DarkTheme::Sepia => "Sepia",
            DarkTheme::Blueprint => "Blueprint",
            DarkTheme::Mat => "Mat",
        }
    }

    fn key(self) -> &'static str {
        match self {
            DarkTheme::Sepia => "sepia",
            DarkTheme::Blueprint => "blueprint",
            DarkTheme::Mat => "mat",
        }
    }

    /// The theme a saved word names. Original and Quiet were tints of either
    /// mode; they are Sepia now.
    fn from_key(key: &str) -> Option<DarkTheme> {
        match key {
            "original" | "quiet" => Some(DarkTheme::Sepia),
            _ => DarkTheme::ALL.into_iter().find(|t| t.key() == key),
        }
    }

    fn palette(self) -> Palette {
        match self {
            // Warm graphite, not espresso.
            DarkTheme::Sepia => Palette {
                hue: 70.0,
                chroma: 0.014,
                surface: 0.27,
                cards: Cards::Dark,
                page: oklch(0.215, 0.012, 70.0),
                ink: None,
                grain: None,
                accent: (oklch(0.8, 0.11, 75.0), oklch(0.22, 0.02, 70.0)),
                accent_ink: None,
                sticky: (0.35, 0.04),
                claude: (0.76, 0.10),
            },
            // The blueprint blue, untouched, with white cards pinned on it.
            DarkTheme::Blueprint => Palette {
                hue: 265.0,
                chroma: 0.025,
                surface: 0.975,
                cards: Cards::Light,
                page: hex(0x1d3fcf),
                ink: Some(hex(0xe8edff)),
                grain: Some(hex(0xffffff).opacity(0.4)),
                accent: (hex(0xffd23f), hex(0x1a2560)),
                accent_ink: Some(hex(0x1d3fcf)),
                sticky: (0.93, 0.05),
                claude: (0.50, 0.15),
            },
            // The same on the mat green.
            DarkTheme::Mat => Palette {
                hue: 160.0,
                chroma: 0.015,
                surface: 0.975,
                cards: Cards::Light,
                page: hex(0x24664c),
                ink: Some(hex(0xedf7f0)),
                grain: Some(hex(0xe2f4e6).opacity(0.32)),
                accent: (hex(0xf2c14e), hex(0x1f2a22)),
                accent_ink: Some(hex(0x24664c)),
                sticky: (0.91, 0.045),
                claude: (0.50, 0.12),
            },
        }
    }

    /// Replaces `c`, the light theme's colors, with this theme's. `dark` says
    /// what the cards are, not what the window is: pale cards on a dark page
    /// get a light theme's rings, shadows and tints.
    pub fn dress(self, c: &mut Colors) {
        let p = self.palette();
        let n = neutrals(p.cards, p.hue, p.chroma, p.surface);
        let dark = p.cards == Cards::Dark;
        let shadow = if dark { p.page } else { n.text };
        *c = Colors {
            neutral_1: n.surface,
            neutral_3: n.n3,
            neutral_4: n.n4,
            neutral_5: n.n5,
            neutral_6: n.n6,
            neutral_7: n.n7,
            neutral_8: n.n8,
            neutral_10: n.text,
            color_1: p.accent.0,
            on_color_1: p.accent.1,
            popup: n.surface,
            backdrop: transparent(shadow),
            shadow,
            canvas: p.page,
            ink: p.ink.unwrap_or(n.ink),
            grain: p.grain.unwrap_or(n.grain),
            accent_ink: p.accent_ink.unwrap_or(p.accent.0),
            page_text: if dark { n.text } else { p.ink.unwrap_or(n.ink) },
            sticky: p.sticky,
            claude: p.claude,
            dark,
            error: c.error,
        };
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
    pub dark_theme: DarkTheme,
    pub pattern: Pattern,
}

impl Backdrop {
    pub const DEFAULT: Backdrop = Backdrop { dark_theme: DarkTheme::Sepia, pattern: Pattern::Dots };

    fn key(self) -> String {
        format!("{} {}", self.dark_theme.key(), self.pattern.key())
    }

    /// A saved choice: a theme word and a pattern word, as `key` writes them,
    /// or the older forms. Tint and pattern were once one word, a drawing
    /// surface keeping its tint (with a grid) and the plain page its dots;
    /// later a tint of either mode, of which only Sepia, Blueprint and Mat
    /// are themes now.
    fn parse(saved: &str) -> Backdrop {
        let with = |dark_theme, pattern| Backdrop { dark_theme, pattern };
        let saved = saved.trim();
        let legacy = match saved {
            "dots" | "quiet" => Some(with(DarkTheme::Sepia, Pattern::Dots)),
            "drafting" => Some(with(DarkTheme::Sepia, Pattern::Grid)),
            "blueprint" => Some(with(DarkTheme::Blueprint, Pattern::Grid)),
            "mat" => Some(with(DarkTheme::Mat, Pattern::Grid)),
            _ => DarkTheme::from_key(saved).map(|theme| with(theme, Pattern::Dots)),
        };
        legacy
            .or_else(|| {
                let (theme, pattern) = saved.split_once(' ')?;
                Some(with(DarkTheme::from_key(theme)?, Pattern::ALL.into_iter().find(|p| p.key() == pattern)?))
            })
            .unwrap_or(Backdrop::DEFAULT)
    }
}

fn hex(value: u32) -> Hsla {
    rgb(value).into()
}

struct Chosen(Backdrop);
impl Global for Chosen {}

pub fn chosen(cx: &App) -> Backdrop {
    cx.try_global::<Chosen>().map_or(Backdrop::DEFAULT, |c| c.0)
}

/// Picks up the backdrop saved last time (Sepia with dots until one is picked).
pub fn load(cx: &mut App) {
    let saved = std::fs::read_to_string(file()).unwrap_or_default();
    cx.set_global(Chosen(Backdrop::parse(&saved)));
}

/// Picks a backdrop, dresses the dark theme in it and remembers it for the
/// next launch.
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
        DarkTheme::ALL
            .into_iter()
            .flat_map(|dark_theme| Pattern::ALL.into_iter().map(move |pattern| Backdrop { dark_theme, pattern }))
    }

    /// Original, then each dark theme, as the app wears them.
    fn every_theme() -> Vec<(String, Colors)> {
        let blue = Accent::from_preference(None);
        let original = colors_for(ThemeMode::Light, Backdrop::DEFAULT, blue);
        let dark = DarkTheme::ALL.map(|dark_theme| {
            let backdrop = Backdrop { dark_theme, ..Backdrop::DEFAULT };
            (dark_theme.label().to_owned(), colors_for(ThemeMode::Dark, backdrop, blue))
        });
        std::iter::once(("Original".to_owned(), original)).chain(dark).collect()
    }

    #[test]
    fn every_theme_reads() {
        for (name, c) in every_theme() {
            let ratio = |a, b| contrast(a, b);
            assert!(ratio(c.neutral_10, c.popup) >= 4.5, "{name}: card text");
            assert!(ratio(c.neutral_7, c.popup) >= 4.5, "{name}: muted text on a card");
            assert!(ratio(c.ink, c.canvas) >= 4.5, "{name}: connection labels on the page");
            // Original wears the system's accent, which is Apple's to size.
            if name != "Original" {
                assert!(ratio(c.color_1, c.canvas) >= 3.0, "{name}: accent on the page");
                assert!(ratio(c.on_color_1, c.color_1) >= 4.5, "{name}: text on the accent");
                assert!(ratio(c.accent_ink, c.popup) >= 3.0, "{name}: accent on a card");
            }
            // A field fill that melts into the page reads as no field.
            assert!(ratio(c.neutral_3, c.canvas) >= 1.05, "{name}: the search field on the page");
        }
    }

    #[test]
    fn pale_cards_on_a_dark_page_style_as_light_in_a_dark_window() {
        let blue = Accent::from_preference(None);
        let dress = |dark_theme| colors_for(ThemeMode::Dark, Backdrop { dark_theme, ..Backdrop::DEFAULT }, blue);
        assert!(dress(DarkTheme::Sepia).dark);
        for theme in [DarkTheme::Blueprint, DarkTheme::Mat] {
            let c = dress(theme);
            assert!(!c.dark, "{theme:?}");
            assert!(contrast(c.popup, c.canvas) >= 4.5, "{theme:?}: a card against its page");
        }
        assert_eq!(dress(DarkTheme::Blueprint).canvas, hex(0x1d3fcf));
        assert_eq!(dress(DarkTheme::Mat).canvas, hex(0x24664c));
    }

    #[test]
    fn a_saved_choice_reads_back_and_old_backdrops_carry_over() {
        for backdrop in every_backdrop() {
            assert_eq!(Backdrop::parse(&backdrop.key()), backdrop);
        }
        let with = |dark_theme, pattern| Backdrop { dark_theme, pattern };
        assert_eq!(Backdrop::parse("dots"), with(DarkTheme::Sepia, Pattern::Dots));
        assert_eq!(Backdrop::parse("sepia\n"), with(DarkTheme::Sepia, Pattern::Dots));
        assert_eq!(Backdrop::parse("quiet"), with(DarkTheme::Sepia, Pattern::Dots));
        assert_eq!(Backdrop::parse("blueprint"), with(DarkTheme::Blueprint, Pattern::Grid));
        assert_eq!(Backdrop::parse("mat"), with(DarkTheme::Mat, Pattern::Grid));
        assert_eq!(Backdrop::parse("drafting"), with(DarkTheme::Sepia, Pattern::Grid));
        assert_eq!(Backdrop::parse("mat dots"), with(DarkTheme::Mat, Pattern::Dots));
        assert_eq!(Backdrop::parse("blueprint none"), with(DarkTheme::Blueprint, Pattern::None));
        assert_eq!(Backdrop::parse("original grid"), with(DarkTheme::Sepia, Pattern::Grid));
        assert_eq!(Backdrop::parse("quiet none"), with(DarkTheme::Sepia, Pattern::None));
        assert_eq!(Backdrop::parse(""), Backdrop::DEFAULT);
        assert_eq!(Backdrop::parse("sepia plaid"), Backdrop::DEFAULT);
    }
}
