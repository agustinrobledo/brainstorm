//! The SecondBrain theme (see GUI.md and gui/themes/secondbrain.md).
//!
//! Literal values live only here; views use the named tokens. Lengths are the
//! theme's resolved pixels expressed in rems of `BASE_REM`, so inside the
//! zoomed canvas they scale with the camera and outside it they are exact.

use gpui::{
    App, AssetSource, BoxShadow, Global, Hsla, Rems, SharedString, Styled, Window,
    WindowAppearance, point, px, rems, rgb,
};
use gpui_component::{ActiveTheme as _, Theme, ThemeMode};
use std::{borrow::Cow, path::PathBuf};

/// The rem size every token length is expressed against (gpui-component's
/// default `font.size`, which Root installs as the window rem size).
pub const BASE_REM: f32 = 16.0;

/// A theme length (spacing, radius, type size) in pixels at zoom 1.
pub fn len(px: f32) -> Rems {
    rems(px / BASE_REM)
}

pub mod space {
    pub const XXS: f32 = 5.0;
    pub const XS: f32 = 10.0;
    pub const S: f32 = 16.0;
    pub const M: f32 = 21.0;
    pub const L: f32 = 31.0;
}

/// Corner radii: XS for tags and chips, S for controls, M for popovers, card
/// for canvas cards. Pills use `rounded_full()`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Radii {
    pub xs: f32,
    pub s: f32,
    pub m: f32,
    pub card: f32,
}

pub const RADII: Radii = Radii { xs: 4.0, s: 7.0, m: 11.0, card: 22.0 };

/// The theme's motion: `animation` in GUI.md.
pub mod motion {
    use std::time::Duration;

    /// Controls, menus and small popovers.
    pub const SMALL: Duration = Duration::from_millis(200);
    /// Dialog-sized surfaces.
    pub const LARGE: Duration = Duration::from_millis(360);
    const LARGE_EASING: [f32; 4] = [0.22, 1.0, 0.36, 1.0];
    const EASING: [f32; 4] = [0.16, 1.0, 0.3, 1.0];
    const LIFT_EASING: [f32; 4] = [0.45, 0.0, 0.25, 1.0];

    /// One breath of a pulse: up and back down.
    pub const PULSE: Duration = Duration::from_millis(1600);

    /// A repeating ease-in-out pulse: 0 to 1 and back over `PULSE`.
    pub fn pulse() -> gpui::Animation {
        gpui::Animation::new(PULSE).repeat().with_easing(gpui::bounce(gpui::ease_in_out))
    }

    /// The Large curve: how far along a move is when `t` of its time has passed.
    pub fn large(t: f32) -> f32 {
        bezier_ease(LARGE_EASING, t)
    }

    /// The Bruma's curve: how far the mist has lifted when `t` of its lift has passed.
    pub fn lift(t: f32) -> f32 {
        bezier_ease(LIFT_EASING, t)
    }

    /// The theme's easing, for `SMALL` motion.
    pub fn small(t: f32) -> f32 {
        bezier_ease(EASING, t)
    }

    fn bezier_ease([x1, y1, x2, y2]: [f32; 4], t: f32) -> f32 {
        let bezier = |a: f32, b: f32, s: f32| {
            let r = 1.0 - s;
            3.0 * r * r * s * a + 3.0 * r * s * s * b + s * s * s
        };
        // The curve's x only grows with its parameter: bisect for the one at `t`.
        let (mut low, mut high) = (0.0, 1.0);
        for _ in 0..20 {
            let mid = (low + high) / 2.0;
            if bezier(x1, x2, mid) < t { low = mid } else { high = mid }
        }
        // Bisection stops just short of a parameter of 0 or 1.
        if t <= 0.0 || t >= 1.0 { t.clamp(0.0, 1.0) } else { bezier(y1, y2, (low + high) / 2.0) }
    }
}

/// The edge of menus and popovers: the text color at this strength. Their
/// fill is solid; GPUI cannot blur what lies behind, and an unblurred
/// see-through fill lets the cards' text show through the menu's.
pub const HAIRLINE: f32 = 0.16;
/// The corners of a highlighted menu row's pill.
pub const MENU_ROW_RADIUS: f32 = 5.0;

/// Thickness of the line that marks where a dragged block lands.
pub const DROP_LINE: f32 = 2.0;
/// How solid a block's preview is while it is dragged.
pub const DRAG_OPACITY: f32 = 0.8;
/// How solid a node or edge stays while it is out of the spotlight.
pub const DIM_OPACITY: f32 = 0.25;

/// A body text style: size and its paired line height. Letter spacing is
/// part of the theme but GPUI has no tracking control.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TextStyle {
    pub size: f32,
    pub line: f32,
}

pub mod text {
    use super::TextStyle;
    pub const XS: TextStyle = TextStyle { size: 13.0, line: 17.0 };
    pub const S: TextStyle = TextStyle { size: 15.0, line: 22.0 };
    pub const M: TextStyle = TextStyle { size: 17.0, line: 26.0 };
    pub const L: TextStyle = TextStyle { size: 26.0, line: 35.0 };
}

pub mod weight {
    use gpui::FontWeight;
    pub const REGULAR: FontWeight = FontWeight(400.0);
    pub const MEDIUM: FontWeight = FontWeight(500.0);
    pub const HEAVY: FontWeight = FontWeight(600.0);
}

pub trait Typography: Styled + Sized {
    fn text_style(self, style: TextStyle) -> Self {
        self.text_size(len(style.size)).line_height(len(style.line))
    }
}

impl<T: Styled> Typography for T {}

/// The theme's colors for the active mode. The transparent level is the solid
/// color at 20%.
#[derive(Clone, Copy)]
pub struct Colors {
    pub neutral_1: Hsla,
    pub neutral_3: Hsla,
    pub neutral_4: Hsla,
    pub neutral_5: Hsla,
    pub neutral_6: Hsla,
    pub neutral_7: Hsla,
    pub neutral_8: Hsla,
    pub neutral_10: Hsla,
    /// The macOS accent color: selection, focus and highlights.
    pub color_1: Hsla,
    pub error: Hsla,
    /// Text and icons on `color_1`.
    pub on_color_1: Hsla,
    /// Popup and card surfaces.
    pub popup: Hsla,
    /// Modal backdrop: the shadow color, transparent.
    pub backdrop: Hsla,
    /// Shadow color.
    pub shadow: Hsla,
    /// The page under the cards.
    pub canvas: Hsla,
    /// Marks drawn straight on the canvas (connections, their labels, group
    /// frames): at least 4.5:1 against `canvas`, since the labels are text.
    pub ink: Hsla,
    /// The backdrop pattern's marks (dots, grid lines).
    pub grain: Hsla,
    /// The accent as it reads on card surfaces (3:1): link text, a group's
    /// name and the minimap's marks. `color_1` itself, unless the theme's
    /// accent was chosen for its page and is lost on pale cards.
    pub accent_ink: Hsla,
    /// Text set straight on the page, outside any card: the board name.
    /// The cards' text where the page is as light or as dark as they are.
    pub page_text: Hsla,
    /// Lightness and chroma of a note's or shape's pastel fill.
    pub sticky: (f32, f32),
    /// Lightness and chroma of Claude's color: its mark and its mist. The hue
    /// is the caller's.
    pub claude: (f32, f32),
    /// Whether the cards are dark: their rings, shadows, tints and shape
    /// edges follow this, not the window's mode.
    pub dark: bool,
}

pub fn transparent(color: Hsla) -> Hsla {
    color.opacity(0.2)
}

fn hex(value: u32) -> Hsla {
    rgb(value).into()
}

/// One of the accent colors macOS offers: Apple's system color, and what
/// reads on it. The dark themes bring accents of their own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Accent {
    light: u32,
    on: u32,
}

const ON_ACCENT: u32 = 0xffffff;
const BLUE: Accent = Accent { light: 0x007aff, on: ON_ACCENT };

/// Each accent by its `AppleAccentColor` value. Blue, the default, is stored
/// as no value at all.
const ACCENTS: [(i64, Accent); 8] = [
    (-1, Accent { light: 0x8e8e93, on: ON_ACCENT }),
    (0, Accent { light: 0xff3b30, on: ON_ACCENT }),
    (1, Accent { light: 0xff9500, on: ON_ACCENT }),
    // White does not read on yellow.
    (2, Accent { light: 0xffcc00, on: 0x1c2026 }),
    (3, Accent { light: 0x28cd41, on: ON_ACCENT }),
    (4, BLUE),
    (5, Accent { light: 0xaf52de, on: ON_ACCENT }),
    (6, Accent { light: 0xff2d55, on: ON_ACCENT }),
];

impl Accent {
    pub fn from_preference(value: Option<i64>) -> Accent {
        ACCENTS.iter().find(|(v, _)| Some(*v) == value).map_or(BLUE, |(_, accent)| *accent)
    }
}

struct SystemAccent(Accent);
impl Global for SystemAccent {}

pub fn accent(cx: &App) -> Accent {
    cx.try_global::<SystemAccent>().map_or(BLUE, |a| a.0)
}

/// The accent chosen in System Settings, or None for the default.
#[cfg(target_os = "macos")]
fn system_accent() -> Option<i64> {
    use std::ffi::{c_char, c_void};
    unsafe extern "C" {
        static kCFPreferencesAnyApplication: *const c_void;
        fn CFStringCreateWithCString(alloc: *const c_void, text: *const c_char, encoding: u32) -> *const c_void;
        fn CFPreferencesAppSynchronize(app: *const c_void) -> u8;
        fn CFPreferencesGetAppIntegerValue(key: *const c_void, app: *const c_void, valid: *mut u8) -> isize;
        fn CFRelease(object: *const c_void);
    }
    const UTF8: u32 = 0x0800_0100;
    // SAFETY: the key is a CFString made here and released once read; the
    // global domain needs no ownership.
    unsafe {
        let key = CFStringCreateWithCString(std::ptr::null(), c"AppleAccentColor".as_ptr(), UTF8);
        if key.is_null() {
            return None;
        }
        // Preferences are cached per process; a change in System Settings shows only after a sync.
        CFPreferencesAppSynchronize(kCFPreferencesAnyApplication);
        let mut valid = 0;
        let value = CFPreferencesGetAppIntegerValue(key, kCFPreferencesAnyApplication, &mut valid);
        CFRelease(key);
        (valid != 0).then_some(value as i64)
    }
}

/// The accent color chosen in Windows' Personalization settings, as the
/// accent above that stands in for it.
#[cfg(target_os = "windows")]
fn system_accent() -> Option<i64> {
    let dwm = windows_registry::CURRENT_USER.open(r"Software\Microsoft\Windows\DWM").ok()?;
    Some(nearest_accent(dwm.get_u32("AccentColor").ok()?))
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn system_accent() -> Option<i64> {
    None
}

/// The preference value of the accent whose light color is nearest to
/// `abgr`, a Windows color (0xAABBGGRR), so its designed light and on
/// colors stand in for it. "Redmean" weighs the channels as the eye does.
#[cfg(any(target_os = "windows", test))]
fn nearest_accent(abgr: u32) -> i64 {
    let [r, g, b] = [abgr, abgr >> 8, abgr >> 16].map(|c| (c & 0xff) as f32);
    let distance = |rgb: u32| {
        let [r2, g2, b2] = [rgb >> 16, rgb >> 8, rgb].map(|c| (c & 0xff) as f32);
        let mean = (r + r2) / 2.;
        (2. + mean / 256.) * (r - r2).powi(2) + 4. * (g - g2).powi(2) + (2. + (255. - mean) / 256.) * (b - b2).powi(2)
    };
    let (value, _) = ACCENTS.iter().min_by(|(_, a), (_, b)| distance(a.light).total_cmp(&distance(b.light))).unwrap();
    *value
}

fn light(accent: Accent) -> Colors {
    let neutral_10 = hex(0x000000);
    Colors {
        neutral_1: hex(0xffffff),
        neutral_3: hex(0xf3f4f6),
        neutral_4: hex(0xe5e7eb),
        neutral_5: hex(0xc8ced5),
        neutral_6: hex(0x9ca2a9),
        // Muted text: 4.5:1 on white.
        neutral_7: hex(0x6c7278),
        neutral_8: hex(0x51565c),
        neutral_10,
        color_1: hex(accent.light),
        error: hex(0xfc032d),
        on_color_1: hex(accent.on),
        popup: hex(0xffffff),
        backdrop: transparent(neutral_10),
        shadow: neutral_10,
        canvas: hex(0xffffff),
        ink: hex(0x6e737a),
        grain: hex(0xe5e7eb),
        accent_ink: hex(accent.light),
        page_text: neutral_10,
        sticky: (0.93, 0.06),
        claude: (0.58, 0.19),
        dark: false,
    }
}

pub fn colors(cx: &App) -> Colors {
    colors_for(cx.theme().mode, crate::backdrop::chosen(cx), accent(cx))
}

/// The colors the app has in `mode`: Original in light, the backdrop's dark
/// theme in dark. Only Original follows the system accent.
pub fn colors_for(mode: ThemeMode, backdrop: crate::backdrop::Backdrop, accent: Accent) -> Colors {
    let mut c = light(accent);
    if mode.is_dark() {
        backdrop.dark_theme.dress(&mut c);
    }
    c
}

/// Elevation M: a contact layer and an ambient layer at 12% strength.
pub fn shadow_m(c: &Colors) -> Vec<BoxShadow> {
    let layer = |y: f32, blur: f32, alpha: f32| BoxShadow {
        color: c.shadow.opacity(alpha),
        offset: point(px(0.), px(y)),
        blur_radius: px(blur),
        spread_radius: px(0.),
        inset: false,
    };
    vec![layer(2., 6., 0x0d as f32 / 255.), layer(8., 24., 0x13 as f32 / 255.)]
}

/// The 1px edge of a card, pill or toolbar group.
pub fn ring_hairline(c: &Colors) -> BoxShadow {
    let color = if c.dark { hex(0xffffff).opacity(0.09) } else { c.neutral_10.opacity(0.06) };
    BoxShadow { color, offset: point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(1.), inset: false }
}

/// A canvas card's elevation: a hairline ring and a soft lift.
pub fn shadow_card(c: &Colors) -> Vec<BoxShadow> {
    let layer = |y: f32, blur: f32, spread: f32, color: Hsla| BoxShadow {
        color,
        offset: point(px(0.), px(y)),
        blur_radius: px(blur),
        spread_radius: px(spread),
        inset: false,
    };
    if c.dark {
        vec![ring_hairline(c), layer(14., 32., -10., hex(0x000000).opacity(0.5))]
    } else {
        vec![
            ring_hairline(c),
            layer(1., 2., 0., c.shadow.opacity(0.06)),
            layer(14., 32., -10., c.shadow.opacity(0.16)),
        ]
    }
}

/// A selected card's mark: a canvas-colored gap, then the accent outside it.
/// Shadows paint in order, so the wider accent ring comes first and the gap
/// over it.
pub fn selection_rings(c: &Colors) -> [BoxShadow; 2] {
    let ring = |color: Hsla, spread: f32| BoxShadow {
        color,
        offset: point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: px(spread),
        inset: false,
    };
    [ring(c.color_1, SELECTION_OUTER), ring(c.canvas, SELECTION_GAP)]
}

const SELECTION_GAP: f32 = 3.0;
const SELECTION_OUTER: f32 = 6.0;

/// The selection/focus ring, drawn as a zero-blur shadow so it never shifts layout.
pub fn ring(color: Hsla) -> BoxShadow {
    BoxShadow {
        color,
        offset: point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: px(2.),
        inset: false,
    }
}

/// The body/display/data family. Falls back to the platform sans when the
/// Allo files have not been added (the stack's `sans-serif`).
const FAMILY: &str = "Allo";
const FALLBACK_FAMILY: &str = ".SystemUIFont";

/// Registers the theme's fonts and points gpui-component's theme (inputs,
/// markdown, Root's inherited font and colors) at the theme tokens.
pub fn install(cx: &mut App) {
    let family = if load_fonts(cx) { FAMILY } else { FALLBACK_FAMILY };
    let _ = CHOSEN_FAMILY.set(family);
    apply(cx);
}

/// The family `install` settled on, for text the canvas shapes itself.
pub fn family() -> &'static str {
    CHOSEN_FAMILY.get().copied().unwrap_or(FALLBACK_FAMILY)
}

/// The family `install` settled on, reapplied on every mode change.
static CHOSEN_FAMILY: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();

/// Switches between light and dark. Changing the mode reloads gpui-component's
/// own theme, so the theme tokens are applied again over it.
pub fn set_mode(mode: ThemeMode, cx: &mut App) {
    Theme::change(mode, None, cx);
    apply(cx);
}

/// What the user picked in Appearance. `System` follows macOS, live.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Appearance {
    System,
    Light,
    Dark,
}

struct ChosenAppearance(Appearance);
impl Global for ChosenAppearance {}


pub fn appearance(cx: &App) -> Appearance {
    cx.try_global::<ChosenAppearance>().map_or(Appearance::System, |c| c.0)
}

/// Applies the appearance and backdrop saved last time (System, Sepia and Dots until
/// picked) and keeps following macOS while it is System.
pub fn follow_saved_appearance(window: &mut Window, cx: &mut App) {
    cx.set_global(ChosenAppearance(saved_appearance()));
    crate::backdrop::load(cx);
    resolve(window, cx);
    window
        .observe_window_appearance(|window, cx| {
            if appearance(cx) == Appearance::System {
                resolve(window, cx);
            }
        })
        .detach();
}

/// Picks an appearance and remembers it for the next launch.
pub fn choose_appearance(choice: Appearance, window: &mut Window, cx: &mut App) {
    apply_appearance(choice, window, cx);
    let file = appearance_file();
    let text = match choice {
        Appearance::System => "system",
        Appearance::Light => "light",
        Appearance::Dark => "dark",
    };
    let saved = std::fs::create_dir_all(brain_core::data_dir())
        .and_then(|()| std::fs::write(&file, text));
    if let Err(e) = saved {
        eprintln!("brain: saving the appearance to {}: {e}", file.display());
    }
}

/// Picks an appearance for this session only.
pub fn apply_appearance(choice: Appearance, window: &Window, cx: &mut App) {
    cx.set_global(ChosenAppearance(choice));
    resolve(window, cx);
}

/// Settles the mode from Appearance (Light is Original, Dark the chosen dark
/// theme, System follows macOS), picks up the system accent and dresses the
/// theme in the backdrop.
pub fn resolve(window: &Window, cx: &mut App) {
    cx.set_global(SystemAccent(Accent::from_preference(system_accent())));
    let mode = match appearance(cx) {
        Appearance::Light => ThemeMode::Light,
        Appearance::Dark => ThemeMode::Dark,
        Appearance::System => match window.appearance() {
            WindowAppearance::Dark | WindowAppearance::VibrantDark => ThemeMode::Dark,
            WindowAppearance::Light | WindowAppearance::VibrantLight => ThemeMode::Light,
        },
    };
    if cx.theme().mode != mode {
        set_mode(mode, cx);
    } else {
        // Same mode, but another dark theme changes the canvas and neutrals.
        apply(cx);
    }
}

fn saved_appearance() -> Appearance {
    match std::fs::read_to_string(appearance_file()).as_deref().map(str::trim) {
        Ok("light") => Appearance::Light,
        Ok("dark") => Appearance::Dark,
        _ => Appearance::System,
    }
}

/// Next to the brain's database, so `BRAIN_HOME` keeps it apart too.
fn appearance_file() -> PathBuf {
    brain_core::data_dir().join("appearance")
}

fn apply(cx: &mut App) {
    let family = CHOSEN_FAMILY.get().copied().unwrap_or(FALLBACK_FAMILY);
    let c = colors(cx);
    Theme::update(cx, |theme| {
        theme.font_family = SharedString::from(family);
        theme.radius = px(RADII.s);
        theme.radius_lg = px(RADII.m);
        theme.shadow = false;
        theme.background = c.neutral_1;
        theme.foreground = c.neutral_10;
        theme.muted = c.neutral_3;
        theme.muted_foreground = c.neutral_7;
        theme.border = c.neutral_4;
        theme.input = c.neutral_4;
        theme.ring = c.color_1;
        theme.caret = c.neutral_10;
        theme.selection = transparent(c.color_1);
        theme.primary = c.color_1;
        theme.primary_foreground = c.on_color_1;
        theme.secondary = c.neutral_3;
        theme.secondary_foreground = c.neutral_10;
        theme.accent = c.neutral_3;
        theme.accent_foreground = c.neutral_10;
        theme.popover = c.popup;
        theme.popover_foreground = c.neutral_10;
        theme.danger = c.error;
        theme.link = c.accent_ink;
        theme.link_hover = c.accent_ink;
        theme.link_active = c.accent_ink;
        theme.overlay = c.backdrop;
        theme.title_bar = c.neutral_1;
        theme.title_bar_border = c.neutral_4;
        theme.list_hover = c.neutral_3;
        theme.list_active = c.neutral_3;
        theme.scrollbar_thumb = c.neutral_5;
        theme.scrollbar_thumb_hover = c.neutral_6;
        // Shown whenever content overflows, not only while scrolling.
        theme.scrollbar_mode = gpui_component::scroll::ScrollbarMode::Always;
    });
}

/// Loads every .otf/.ttf in the first font folder found: the app bundle's
/// `Resources/fonts`, then the `fonts` folder beside the exe that the Windows
/// install has, then this crate's `assets/fonts` for dev builds.
/// Returns whether Allo is now available.
fn load_fonts(cx: &mut App) -> bool {
    let exe_dir = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.to_path_buf()));
    let bundled = exe_dir.as_ref().and_then(|dir| Some(dir.parent()?.join("Resources/fonts")));
    let installed = exe_dir.map(|dir| dir.join("fonts"));
    let dev = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/fonts");
    let Some(dir) = bundled.into_iter().chain(installed).chain([dev]).find(|d| d.is_dir()) else {
        return false;
    };
    let fonts: Vec<Cow<'static, [u8]>> = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|p| p.extension().is_some_and(|e| e == "otf" || e == "ttf"))
        .filter_map(|p| std::fs::read(p).ok().map(Cow::Owned))
        .collect();
    if fonts.is_empty() {
        eprintln!("brain: no Allo files in {}; using the system font", dir.display());
        return false;
    }
    if let Err(e) = cx.text_system().add_fonts(fonts) {
        eprintln!("brain: loading fonts from {}: {e:#}", dir.display());
        return false;
    }
    let loaded = cx.text_system().all_font_names().iter().any(|n| n == FAMILY);
    if !loaded {
        eprintln!("brain: fonts in {} do not include {FAMILY}; using the system font", dir.display());
    }
    loaded
}

/// Embedded icon artwork (Phosphor, regular weight).
pub struct Assets;

pub const ICON_ARROW_UP_RIGHT: &str = "icons/arrow-up-right.svg";
pub const ICON_SPARKLE: &str = "icons/sparkle.svg";
pub const ICON_MINUS: &str = "icons/minus.svg";
pub const ICON_PLUS: &str = "icons/plus.svg";
pub const ICON_CORNERS_OUT: &str = "icons/corners-out.svg";
pub const ICON_MAGNIFYING_GLASS: &str = "icons/magnifying-glass.svg";
pub const ICON_SUN: &str = "icons/sun.svg";
pub const ICON_MOON: &str = "icons/moon.svg";
pub const ICON_CIRCLE_HALF: &str = "icons/circle-half.svg";
pub const ICON_SLIDERS: &str = "icons/sliders-horizontal.svg";
pub const ICON_CHECK: &str = "icons/check.svg";
pub const ICON_FILE: &str = "icons/file.svg";
pub const ICON_DOTS_SIX_VERTICAL: &str = "icons/dots-six-vertical.svg";
pub const ICON_X: &str = "icons/x.svg";
pub const ICON_CARET_DOWN: &str = "icons/caret-down.svg";
pub const ICON_TEXT_T: &str = "icons/text-t.svg";
pub const ICON_TEXT_H_ONE: &str = "icons/text-h-one.svg";
pub const ICON_TEXT_H_TWO: &str = "icons/text-h-two.svg";
pub const ICON_TEXT_H_THREE: &str = "icons/text-h-three.svg";
pub const ICON_LIST_BULLETS: &str = "icons/list-bullets.svg";
pub const ICON_LIST_NUMBERS: &str = "icons/list-numbers.svg";
pub const ICON_CHECK_SQUARE: &str = "icons/check-square.svg";
pub const ICON_CODE: &str = "icons/code.svg";
pub const ICON_IMAGE: &str = "icons/image.svg";
pub const ICON_LINK: &str = "icons/link.svg";
pub const ICON_PENCIL_SIMPLE: &str = "icons/pencil-simple.svg";
pub const ICON_TRASH: &str = "icons/trash.svg";
pub const ICON_CLOCK_COUNTER_CLOCKWISE: &str = "icons/clock-counter-clockwise.svg";
pub const ICON_WARNING_CIRCLE: &str = "icons/warning-circle.svg";
pub const ICON_PLAY: &str = "icons/play.svg";
/// Digits of one width, so a count does not shift its neighbors as it changes.
pub fn tabular() -> gpui::FontFeatures {
    gpui::FontFeatures(std::sync::Arc::new(vec![("ss01".to_owned(), 1), ("tnum".to_owned(), 1)]))
}

/// Allo's single-story a. Text is shaped with it wherever it is drawn or
/// measured, so wrapping agrees with what is painted.
pub fn features() -> gpui::FontFeatures {
    gpui::FontFeatures(std::sync::Arc::new(vec![("ss01".to_owned(), 1)]))
}

/// OKLCH to sRGB, clamped into gamut. `h_deg` is the hue in degrees.
pub fn oklch(l: f32, c: f32, h_deg: f32) -> Hsla {
    let h = h_deg.to_radians();
    let (a, b) = (c * h.cos(), c * h.sin());
    let l_ = l + 0.396338 * a + 0.215804 * b;
    let m_ = l - 0.105561 * a - 0.063854 * b;
    let s_ = l - 0.089484 * a - 1.291486 * b;
    let (l3, m3, s3) = (l_.powi(3), m_.powi(3), s_.powi(3));
    let linear = [
        4.076742 * l3 - 3.307712 * m3 + 0.230970 * s3,
        -1.268438 * l3 + 2.609757 * m3 - 0.341319 * s3,
        -0.004196 * l3 - 0.703419 * m3 + 1.707615 * s3,
    ];
    let encode = |v: f32| {
        let v = v.clamp(0.0, 1.0);
        if v <= 0.0031308 { 12.92 * v } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
    };
    gpui::Rgba { r: encode(linear[0]), g: encode(linear[1]), b: encode(linear[2]), a: 1.0 }.into()
}

/// The six hues a note or shape can be colored, in `brain_core::Hue` order.
pub const STICKY_HUES: [f32; 6] = [99.0, 250.0, 300.0, 55.0, 355.0, 150.0];

/// The hue in degrees that colors `node`: the one the user chose, else one
/// fixed by its id so it stays the same across runs.
pub fn hue_of(node: &brain_core::Node) -> f32 {
    match node.color {
        Some(hue) => hue_degrees(hue),
        None => {
            // FNV-1a: std's hashers are seeded per process.
            let hash = node.id.0.bytes().fold(0xcbf29ce484222325_u64, |h, byte| (h ^ u64::from(byte)).wrapping_mul(0x100000001b3));
            STICKY_HUES[(hash % STICKY_HUES.len() as u64) as usize]
        }
    }
}

pub fn hue_degrees(hue: brain_core::Hue) -> f32 {
    let at = brain_core::Hue::ALL.iter().position(|h| *h == hue).expect("ALL lists every hue");
    STICKY_HUES[at]
}

/// The pastel fill of a title-only note or a shape.
pub fn sticky(node: &brain_core::Node, c: &Colors) -> Hsla {
    swatch(hue_of(node), c)
}

/// The pastel fill at `hue` degrees.
pub fn swatch(hue: f32, c: &Colors) -> Hsla {
    let (l, chroma) = c.sticky;
    // Yellow at the others' lightness reads as olive: a pastel yellow sits higher and fuller.
    if hue == STICKY_HUES[0] && !c.dark {
        return oklch(l + 0.028, chroma + 0.026, hue);
    }
    oklch(l, chroma, hue)
}

/// The dot that stands for `hue` degrees in a color picker. Brighter than the
/// fill, because six dark fills side by side are too close to tell apart.
pub fn chip(hue: f32) -> Hsla {
    if hue == STICKY_HUES[0] {
        return oklch(0.88, 0.14, hue);
    }
    oklch(0.78, 0.13, hue)
}

/// The soft tint behind a colored note that has a body.
pub fn tint(hue: f32, c: &Colors) -> Hsla {
    if c.dark { oklch(0.27, 0.02, hue) } else { oklch(0.975, 0.02, hue) }
}

pub const ICON_TRAY: &str = "icons/tray.svg";
pub const ICON_MAP_TRIFOLD: &str = "icons/map-trifold.svg";
pub const ICON_LIST: &str = "icons/list.svg";
pub const ICON_CARET_RIGHT: &str = "icons/caret-right.svg";
pub const ICON_CURSOR: &str = "icons/cursor.svg";
pub const ICON_NOTE: &str = "icons/note.svg";
pub const ICON_SQUARE: &str = "icons/square.svg";
pub const ICON_SQUARE_ROUNDED: &str = "icons/square-rounded.svg";
pub const ICON_CIRCLE: &str = "icons/circle.svg";
pub const ICON_DIAMOND: &str = "icons/diamond.svg";

const ICONS: &[(&str, &[u8])] = &[
    (ICON_ARROW_UP_RIGHT, include_bytes!("../assets/icons/arrow-up-right.svg")),
    (ICON_SPARKLE, include_bytes!("../assets/icons/sparkle.svg")),
    (ICON_MINUS, include_bytes!("../assets/icons/minus.svg")),
    (ICON_PLUS, include_bytes!("../assets/icons/plus.svg")),
    (ICON_CORNERS_OUT, include_bytes!("../assets/icons/corners-out.svg")),
    (ICON_MAGNIFYING_GLASS, include_bytes!("../assets/icons/magnifying-glass.svg")),
    (ICON_SUN, include_bytes!("../assets/icons/sun.svg")),
    (ICON_WARNING_CIRCLE, include_bytes!("../assets/icons/warning-circle.svg")),
    (ICON_MOON, include_bytes!("../assets/icons/moon.svg")),
    (ICON_CIRCLE_HALF, include_bytes!("../assets/icons/circle-half.svg")),
    (ICON_SLIDERS, include_bytes!("../assets/icons/sliders-horizontal.svg")),
    (ICON_CHECK, include_bytes!("../assets/icons/check.svg")),
    (ICON_FILE, include_bytes!("../assets/icons/file.svg")),
    (ICON_DOTS_SIX_VERTICAL, include_bytes!("../assets/icons/dots-six-vertical.svg")),
    (ICON_X, include_bytes!("../assets/icons/x.svg")),
    (ICON_CARET_DOWN, include_bytes!("../assets/icons/caret-down.svg")),
    (ICON_TEXT_T, include_bytes!("../assets/icons/text-t.svg")),
    (ICON_TEXT_H_ONE, include_bytes!("../assets/icons/text-h-one.svg")),
    (ICON_TEXT_H_TWO, include_bytes!("../assets/icons/text-h-two.svg")),
    (ICON_TEXT_H_THREE, include_bytes!("../assets/icons/text-h-three.svg")),
    (ICON_LIST_BULLETS, include_bytes!("../assets/icons/list-bullets.svg")),
    (ICON_LIST_NUMBERS, include_bytes!("../assets/icons/list-numbers.svg")),
    (ICON_CHECK_SQUARE, include_bytes!("../assets/icons/check-square.svg")),
    (ICON_CODE, include_bytes!("../assets/icons/code.svg")),
    (ICON_IMAGE, include_bytes!("../assets/icons/image.svg")),
    (ICON_LINK, include_bytes!("../assets/icons/link.svg")),
    (ICON_PENCIL_SIMPLE, include_bytes!("../assets/icons/pencil-simple.svg")),
    (ICON_TRASH, include_bytes!("../assets/icons/trash.svg")),
    (ICON_CLOCK_COUNTER_CLOCKWISE, include_bytes!("../assets/icons/clock-counter-clockwise.svg")),
    (ICON_PLAY, include_bytes!("../assets/icons/play.svg")),
    (ICON_TRAY, include_bytes!("../assets/icons/tray.svg")),
    (ICON_MAP_TRIFOLD, include_bytes!("../assets/icons/map-trifold.svg")),
    (ICON_LIST, include_bytes!("../assets/icons/list.svg")),
    (ICON_CARET_RIGHT, include_bytes!("../assets/icons/caret-right.svg")),
    (ICON_CURSOR, include_bytes!("../assets/icons/cursor.svg")),
    (ICON_NOTE, include_bytes!("../assets/icons/note.svg")),
    (ICON_SQUARE, include_bytes!("../assets/icons/square.svg")),
    (ICON_SQUARE_ROUNDED, include_bytes!("../assets/icons/square-rounded.svg")),
    (ICON_CIRCLE, include_bytes!("../assets/icons/circle.svg")),
    (ICON_DIAMOND, include_bytes!("../assets/icons/diamond.svg")),
];

/// The app's icons, then gpui-component's for the paths its widgets ask for,
/// such as the Windows window buttons.
impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        match ICONS.iter().find(|(p, _)| *p == path) {
            Some((_, bytes)) => Ok(Some(Cow::Borrowed(*bytes))),
            None => gpui_kit_assets::Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        let ours = ICONS.iter().map(|(p, _)| SharedString::from(*p)).filter(|p| p.starts_with(path));
        Ok(ours.chain(gpui_kit_assets::Assets.list(path)?).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backdrop::Backdrop;

    #[test]
    fn the_window_buttons_have_artwork() {
        for name in ["window-minimize", "window-maximize", "window-restore", "window-close"] {
            let svg = Assets.load(&format!("icons/{name}.svg")).unwrap().expect(name);
            assert!(svg.starts_with(b"<"), "{name} is an svg");
        }
        assert_eq!(Assets.load(ICON_X).unwrap().unwrap().as_ref(), include_bytes!("../assets/icons/x.svg"), "the app's own icon wins");
    }

    #[test]
    fn the_system_accent_colors_selection_and_white_reads_on_it_except_on_yellow() {
        let light = |pref| {
            let c = colors_for(ThemeMode::Light, Backdrop::DEFAULT, Accent::from_preference(pref));
            (c.color_1, c.on_color_1)
        };
        assert_eq!(light(None), (hex(0x007aff), hex(0xffffff)), "blue when unset");
        assert_eq!(light(Some(5)), (hex(0xaf52de), hex(0xffffff)));
        assert_eq!(light(Some(-1)), (hex(0x8e8e93), hex(0xffffff)));
        assert_eq!(light(Some(2)), (hex(0xffcc00), hex(0x1c2026)));
        assert_eq!(light(Some(42)), (hex(0x007aff), hex(0xffffff)), "unknown values fall back to blue");
        let night = |pref| colors_for(ThemeMode::Dark, Backdrop::DEFAULT, Accent::from_preference(pref)).color_1;
        assert_eq!(night(Some(6)), night(None), "a dark theme brings its own accent");
    }

    #[test]
    fn oklch_converts_to_srgb() {
        let red = oklch(0.6279554, 0.2576833, 29.233_885).to_rgb();
        let close = |got: f32, want: f32| (got - want).abs() <= 1.0 / 255.0;
        assert!(close(red.r, 1.0) && close(red.g, 0.0) && close(red.b, 0.0), "red: {red:?}");
        let white = oklch(1.0, 0.0, 0.0).to_rgb();
        assert!(close(white.r, 1.0) && close(white.g, 1.0) && close(white.b, 1.0), "white: {white:?}");
        let black = oklch(0.0, 0.0, 0.0).to_rgb();
        assert!(close(black.r, 0.0) && close(black.g, 0.0) && close(black.b, 0.0), "black: {black:?}");
    }

    #[test]
    fn a_sticky_keeps_its_color_per_id_and_an_explicit_color_wins() {
        let c = colors_for(ThemeMode::Light, Backdrop::DEFAULT, Accent::from_preference(None));
        let node = |id: &str, color| brain_core::Node {
            id: brain_core::NodeId(id.to_owned()),
            board: Default::default(),
            kind: brain_core::NodeKind::Note,
            title: String::new(),
            body: String::new(),
            rect: brain_core::Rect { x: 0., y: 0., w: 1., h: 1. },
            created_at: 0,
            updated_at: 0,
            cover: None,
            origin: Default::default(),
            content: None,
            pdf: false,
            color,
        };
        assert_eq!(sticky(&node("a", None), &c), sticky(&node("a", None), &c));
        let distinct: std::collections::HashSet<u32> =
            (0..40).map(|i| sticky(&node(&format!("node-{i}"), None), &c).h.to_bits()).collect();
        assert!(distinct.len() > 1, "forty ids all drew one hue");
        let dark = colors_for(ThemeMode::Dark, Backdrop::DEFAULT, Accent::from_preference(None));
        assert!(sticky(&node("a", None), &dark).l < sticky(&node("a", None), &c).l);
        assert_eq!(hue_of(&node("a", Some(brain_core::Hue::Blue))), 250.0);
        assert_eq!(hue_of(&node("zzz", Some(brain_core::Hue::Green))), 150.0);
    }

    #[test]
    fn a_windows_accent_takes_the_nearest_designed_accent() {
        // Windows' own swatches, as the registry stores them: 0xAABBGGRR.
        let swatches = [
            0xffd47800, // blue, the default
            0xff2311e8, // red
            0xff008cff, // orange
            0xff00b9ff, // gold
            0xff107c10, // green
            0xff981788, // purple
            0xff8c00e3, // pink
            0xff767676, // gray
        ];
        assert_eq!(swatches.map(nearest_accent), [4, 0, 1, 2, 3, 5, 6, -1]);
    }
}
