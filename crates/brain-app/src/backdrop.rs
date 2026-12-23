//! The surface under the cards, in two independent choices. The theme is
//! the palette the app wears, picked like a color theme in a code editor:
//! Default, the light theme, is `style::light`; Sepia, Mat and Blueprint are
//! dark. Each theme lives in one mode only and the app never follows the
//! system's, so the table below is the whole of "theme": Sepia is warm
//! graphite all the way through; Blueprint and Mat keep the app's blueprint
//! blue and mat green for the page and pin pale cards on it, with an accent
//! that reads on the page. The pattern, picked apart from the theme, only
//! marks the page. Corners stay the app's.
//!
//! Everything is drawn in world space, so it pans and zooms with the cards.

use crate::camera::Camera;
use crate::style::{Colors, oklch, transparent};
use gpui::{App, Bounds, Global, Hsla, Pixels, Window, fill, point, px, rgb, size};
use gpui_component::ThemeMode;

/// One grid cell, in world units.
pub const STEP: f32 = 24.0;

/// How strong a grid's lines are next to a dot: lines run the whole page,
/// so at a dot's strength they would cover it.
const FINE_LINE: f32 = 0.35;
const HEAVY_LINE: f32 = 0.7;
/// A heavy grid line every this many cells.
const HEAVY_EVERY: i64 = 4;

/// The palette the app wears, and with it the window's mode.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Theme {
    Default,
    Sepia,
    Mat,
    Blueprint,
}

/// Whether a theme's cards, bars and menus are darker or paler than its page.
#[derive(Clone, Copy, PartialEq)]
enum Cards {
    Dark,
    Light,
}

/// Everything a themed palette is made of. The neutrals follow from the hue,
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
    /// The tools' fill: the page's own hue, much darker.
    tools: Hsla,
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

impl Theme {
    pub const ALL: [Theme; 4] = [Theme::Default, Theme::Sepia, Theme::Mat, Theme::Blueprint];

    pub fn label(self) -> &'static str {
        match self {
            Theme::Default => "Default",
            Theme::Sepia => "Sepia",
            Theme::Mat => "Mat",
            Theme::Blueprint => "Blueprint",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Theme::Default => "default",
            Theme::Sepia => "sepia",
            Theme::Mat => "mat",
            Theme::Blueprint => "blueprint",
        }
    }

    /// The mode the window wears with this theme.
    pub fn mode(self) -> ThemeMode {
        match self {
            Theme::Default => ThemeMode::Light,
            Theme::Sepia | Theme::Mat | Theme::Blueprint => ThemeMode::Dark,
        }
    }

    /// The theme a saved word names. Original and Quiet were tints of either
    /// mode; they are Sepia now.
    fn from_key(key: &str) -> Option<Theme> {
        match key {
            "original" | "quiet" => Some(Theme::Sepia),
            _ => Theme::ALL.into_iter().find(|t| t.key() == key),
        }
    }

    /// `None` for Default, which is `style::light` as it is.
    fn palette(self) -> Option<Palette> {
        Some(match self {
            Theme::Default => return None,
            // Warm graphite, not espresso.
            Theme::Sepia => Palette {
                hue: 70.0,
                chroma: 0.014,
                surface: 0.27,
                cards: Cards::Dark,
                page: oklch(0.215, 0.012, 70.0),
                ink: None,
                grain: None,
                accent: (oklch(0.8, 0.11, 75.0), oklch(0.22, 0.02, 70.0)),
                accent_ink: None,
                sticky: (0.40, 0.065),
                claude: (0.76, 0.10),
                tools: oklch(0.14, 0.012, 70.0),
            },
            // The blueprint blue, untouched, with white cards pinned on it.
            Theme::Blueprint => Palette {
                hue: 265.0,
                chroma: 0.025,
                surface: 0.975,
                cards: Cards::Light,
                page: hex(0x1d3fcf),
                ink: Some(hex(0xe8edff)),
                grain: Some(hex(0xffffff).opacity(0.4)),
                accent: (hex(0xffd23f), hex(0x1a2560)),
                accent_ink: Some(hex(0x1d3fcf)),
                sticky: (0.90, 0.085),
                claude: (0.50, 0.15),
                tools: hex(0x0c1a57),
            },
            // The same on the mat green.
            Theme::Mat => Palette {
                hue: 160.0,
                chroma: 0.015,
                surface: 0.975,
                cards: Cards::Light,
                page: hex(0x24664c),
                ink: Some(hex(0xedf7f0)),
                grain: Some(hex(0xe2f4e6).opacity(0.32)),
                accent: (hex(0xf2c14e), hex(0x1f2a22)),
                accent_ink: Some(hex(0x24664c)),
                sticky: (0.89, 0.08),
                claude: (0.50, 0.12),
                tools: hex(0x0d2b1f),
            },
        })
    }

    /// Replaces `c`, the light theme's colors, with this theme's. `dark` says
    /// what the cards are, not what the window is: pale cards on a dark page
    /// get a light theme's rings, shadows and tints.
    pub fn dress(self, c: &mut Colors) {
        let Some(p) = self.palette() else { return };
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
            tools: p.tools,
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
    pub theme: Theme,
    pub pattern: Pattern,
}

impl Backdrop {
    pub const DEFAULT: Backdrop = Backdrop { theme: Theme::Default, pattern: Pattern::Dots };

    fn key(self) -> String {
        format!("{} {}", self.theme.key(), self.pattern.key())
    }

    /// A saved choice: a theme word and a pattern word, as `key` writes them,
    /// or the older forms. Tint and pattern were once one word, a drawing
    /// surface keeping its tint (with a grid) and the plain page its dots;
    /// later a tint of either mode, of which only Sepia, Blueprint and Mat
    /// are themes now.
    fn parse(saved: &str) -> Option<Backdrop> {
        let with = |theme, pattern| Backdrop { theme, pattern };
        let saved = saved.trim();
        match saved {
            "dots" | "quiet" => return Some(with(Theme::Sepia, Pattern::Dots)),
            "drafting" => return Some(with(Theme::Sepia, Pattern::Grid)),
            "blueprint" => return Some(with(Theme::Blueprint, Pattern::Grid)),
            "mat" => return Some(with(Theme::Mat, Pattern::Grid)),
            _ => {}
        }
        if let Some(theme) = Theme::from_key(saved) {
            return Some(with(theme, Pattern::Dots));
        }
        let (theme, pattern) = saved.split_once(' ')?;
        Some(with(Theme::from_key(theme)?, Pattern::ALL.into_iter().find(|p| p.key() == pattern)?))
    }

    /// The choice an install made before there was one theme picker, from the
    /// contents of its `appearance` and `backdrop` files. Light was Default;
    /// Dark wore the backdrop's dark theme (Sepia if it named none); System
    /// wore whichever the window showed, `system_dark`. With neither file
    /// there is nothing to carry over.
    fn migrate(appearance: Option<&str>, backdrop: Option<&str>, system_dark: bool) -> Backdrop {
        if appearance.is_none() && backdrop.is_none() {
            return Backdrop::DEFAULT;
        }
        let old = backdrop.and_then(Backdrop::parse);
        let pattern = old.map_or(Pattern::Dots, |b| b.pattern);
        let night = match appearance.map(str::trim) {
            Some("light") => false,
            Some("dark") => true,
            _ => system_dark,
        };
        let theme = match old {
            Some(b) if night && b.theme != Theme::Default => b.theme,
            _ if night => Theme::Sepia,
            _ => Theme::Default,
        };
        Backdrop { theme, pattern }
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

/// Picks up the choice saved last time (Default with dots until one is
/// picked). The first launch after the Appearance setting went away reads the
/// old files once, and saves what they came to; `system_dark` is what the
/// window shows then.
pub fn load(system_dark: bool, cx: &mut App) {
    let read = |name: &str| std::fs::read_to_string(brain_core::data_dir().join(name)).ok();
    let backdrop = match read(FILE).as_deref().and_then(Backdrop::parse) {
        Some(saved) => saved,
        None => {
            let migrated = Backdrop::migrate(read("appearance").as_deref(), read("backdrop").as_deref(), system_dark);
            save(migrated);
            migrated
        }
    };
    cx.set_global(Chosen(backdrop));
}

/// Wears `backdrop` for this session only.
pub fn apply(backdrop: Backdrop, window: &Window, cx: &mut App) {
    cx.set_global(Chosen(backdrop));
    crate::style::resolve(window, cx);
}

/// Picks a backdrop and remembers it for the next launch.
pub fn choose(backdrop: Backdrop, window: &Window, cx: &mut App) {
    apply(backdrop, window, cx);
    save(backdrop);
}

fn save(backdrop: Backdrop) {
    let file = brain_core::data_dir().join(FILE);
    let saved = std::fs::create_dir_all(brain_core::data_dir()).and_then(|()| std::fs::write(&file, backdrop.key()));
    if let Err(e) = saved {
        eprintln!("brain: saving the theme to {}: {e}", file.display());
    }
}

/// In the brain's data directory, so `BRAIN_HOME` keeps it apart too.
const FILE: &str = "theme";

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
        Theme::ALL.into_iter().flat_map(|theme| Pattern::ALL.into_iter().map(move |pattern| Backdrop { theme, pattern }))
    }

    /// Every theme, as the app wears it.
    fn every_theme() -> Vec<(&'static str, Colors)> {
        let blue = Accent::from_preference(None);
        Theme::ALL.map(|theme| (theme.label(), colors_for(Backdrop { theme, ..Backdrop::DEFAULT }, blue))).into()
    }

    #[test]
    fn every_theme_reads() {
        for (name, c) in every_theme() {
            let ratio = |a, b| contrast(a, b);
            assert!(ratio(c.neutral_10, c.popup) >= 4.5, "{name}: card text");
            assert!(ratio(c.neutral_7, c.popup) >= 4.5, "{name}: muted text on a card");
            assert!(ratio(c.ink, c.canvas) >= 4.5, "{name}: connection labels on the page");
            // Default wears the system's accent, which is Apple's to size.
            if name != "Default" {
                assert!(ratio(c.color_1, c.canvas) >= 3.0, "{name}: accent on the page");
                assert!(ratio(c.on_color_1, c.color_1) >= 4.5, "{name}: text on the accent");
                assert!(ratio(c.accent_ink, c.popup) >= 3.0, "{name}: accent on a card");
            }
            // A field fill that melts into the page reads as no field.
            assert!(ratio(c.neutral_1, c.canvas) >= 1.05, "{name}: the search field on the page");
            let t = crate::style::on_tools(&c);
            assert!(ratio(t.neutral_10, t.neutral_3) >= 4.5, "{name}: a hovered tool");
            assert!(ratio(t.neutral_7, t.neutral_1) >= 4.5, "{name}: muted text on the tools");
            assert!(ratio(t.neutral_1, c.popup) >= 1.2, "{name}: the tools beside a card");
            for hue in crate::style::STICKY_HUES {
                assert!(ratio(c.neutral_10, crate::style::swatch(hue, &c)) >= 4.5, "{name}: a title on a colored note");
                assert!(ratio(c.neutral_8, crate::style::tint(hue, &c)) >= 4.5, "{name}: body text on a tinted note");
            }
        }
    }

    #[test]
    fn the_themes_keep_their_order_modes_and_pages() {
        assert_eq!(Theme::ALL.map(Theme::label), ["Default", "Sepia", "Mat", "Blueprint"]);
        assert_eq!(Theme::ALL.map(Theme::key), ["default", "sepia", "mat", "blueprint"]);
        assert_eq!(Theme::ALL.map(Theme::mode), [ThemeMode::Light, ThemeMode::Dark, ThemeMode::Dark, ThemeMode::Dark]);
        let blue = Accent::from_preference(None);
        let dress = |theme| colors_for(Backdrop { theme, ..Backdrop::DEFAULT }, blue);
        assert!(contrast(dress(Theme::Default).popup, dress(Theme::Default).canvas) >= 1.15, "white cards stand off the page");
        assert!(!dress(Theme::Default).dark);
        assert!(dress(Theme::Sepia).dark);
        for theme in [Theme::Blueprint, Theme::Mat] {
            let c = dress(theme);
            assert!(!c.dark, "{theme:?}: pale cards style as light");
            assert!(contrast(c.popup, c.canvas) >= 4.5, "{theme:?}: a card against its page");
        }
        assert_eq!(dress(Theme::Blueprint).canvas, hex(0x1d3fcf));
        assert_eq!(dress(Theme::Mat).canvas, hex(0x24664c));
    }

    #[test]
    fn a_saved_choice_reads_back_and_old_backdrops_carry_over() {
        for backdrop in every_backdrop() {
            assert_eq!(Backdrop::parse(&backdrop.key()), Some(backdrop));
        }
        let with = |theme, pattern| Some(Backdrop { theme, pattern });
        assert_eq!(Backdrop::parse("default grid"), with(Theme::Default, Pattern::Grid));
        assert_eq!(Backdrop::parse("dots"), with(Theme::Sepia, Pattern::Dots));
        assert_eq!(Backdrop::parse("sepia\n"), with(Theme::Sepia, Pattern::Dots));
        assert_eq!(Backdrop::parse("quiet"), with(Theme::Sepia, Pattern::Dots));
        assert_eq!(Backdrop::parse("blueprint"), with(Theme::Blueprint, Pattern::Grid));
        assert_eq!(Backdrop::parse("mat"), with(Theme::Mat, Pattern::Grid));
        assert_eq!(Backdrop::parse("drafting"), with(Theme::Sepia, Pattern::Grid));
        assert_eq!(Backdrop::parse("mat dots"), with(Theme::Mat, Pattern::Dots));
        assert_eq!(Backdrop::parse("blueprint none"), with(Theme::Blueprint, Pattern::None));
        assert_eq!(Backdrop::parse("original grid"), with(Theme::Sepia, Pattern::Grid));
        assert_eq!(Backdrop::parse("quiet none"), with(Theme::Sepia, Pattern::None));
        assert_eq!(Backdrop::parse(""), None);
        assert_eq!(Backdrop::parse("sepia plaid"), None);
    }

    #[test]
    fn an_old_install_keeps_the_look_it_had_on_the_first_launch() {
        let with = |theme, pattern| Backdrop { theme, pattern };
        let migrate = Backdrop::migrate;
        assert_eq!(migrate(None, None, false), Backdrop::DEFAULT);
        assert_eq!(migrate(None, None, true), Backdrop::DEFAULT, "a fresh install is Default whatever the system");
        assert_eq!(migrate(Some("light"), Some("mat grid"), true), with(Theme::Default, Pattern::Grid));
        assert_eq!(migrate(Some("light\n"), None, true), with(Theme::Default, Pattern::Dots));
        assert_eq!(migrate(Some("dark"), Some("blueprint none"), false), with(Theme::Blueprint, Pattern::None));
        assert_eq!(migrate(Some("dark"), Some("mat"), false), with(Theme::Mat, Pattern::Grid));
        assert_eq!(migrate(Some("dark"), None, false), with(Theme::Sepia, Pattern::Dots));
        assert_eq!(migrate(Some("system"), Some("mat dots"), true), with(Theme::Mat, Pattern::Dots));
        assert_eq!(migrate(Some("system"), Some("mat dots"), false), with(Theme::Default, Pattern::Dots));
        assert_eq!(migrate(None, Some("blueprint grid"), true), with(Theme::Blueprint, Pattern::Grid), "no appearance file was System");
        assert_eq!(migrate(None, Some("blueprint grid"), false), with(Theme::Default, Pattern::Grid));
        assert_eq!(migrate(Some("system"), None, true), with(Theme::Sepia, Pattern::Dots));
        assert_eq!(migrate(Some("dark"), Some("garbage"), false), with(Theme::Sepia, Pattern::Dots));
    }
}
