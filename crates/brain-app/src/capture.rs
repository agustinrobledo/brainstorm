//! Quick capture: a small floating window, opened by a system-wide hotkey,
//! that drops a note or a link into the inbox without the app's own window.

use crate::style::{self, ICON_CHECK, Typography as _, len, motion, space, text, weight};
use crate::toolbar::icon;
use brain_core::{BoardId, Store, run_capture_worker};
use gpui::{
    Animation, AnimationExt as _, App, AppContext as _, Bounds, Context, Entity, Global,
    InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Render, Styled as _, Subscription,
    Window, WindowBounds, WindowHandle, WindowKind, WindowOptions, canvas, div,
    point, px, size,
};
use gpui_component::{
    ActiveTheme as _,
    input::{Escape, InputEvent, Textarea, TextareaState},
};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::time::Duration;

/// What the field's text becomes.
#[derive(Debug, PartialEq)]
pub enum Capture {
    Empty,
    Link(String),
    Note { title: String, body: String },
}

/// The longest a title gets; what runs past it starts the body.
const MAX_TITLE: usize = 120;

pub fn parse(text: &str) -> Capture {
    let text = text.trim();
    if text.is_empty() {
        return Capture::Empty;
    }
    if is_link(text) {
        return Capture::Link(text.to_owned());
    }
    let (first, rest) = text.split_once('\n').unwrap_or((text, ""));
    let first = first.trim();
    let (title, overflow) = split_title(first);
    let rest = rest.trim();
    let body = match (overflow.is_empty(), rest.is_empty()) {
        (true, _) => rest.to_owned(),
        (false, true) => overflow.to_owned(),
        (false, false) => format!("{overflow}\n{rest}"),
    };
    Capture::Note { title: title.to_owned(), body }
}

/// `line` cut to `MAX_TITLE` characters, at the last space if it has one, and the rest.
fn split_title(line: &str) -> (&str, &str) {
    let Some((end, _)) = line.char_indices().nth(MAX_TITLE) else {
        return (line, "");
    };
    let cut = line[..end].rfind(' ').filter(|&at| at > 0).unwrap_or(end);
    (line[..cut].trim_end(), line[cut..].trim_start())
}

/// One token that `Store::create_link` would be right to take: an http(s)
/// address, or a bare domain like `example.com/x`. The store itself accepts
/// any word, so plain prose has to be told apart here.
fn is_link(token: &str) -> bool {
    if token.contains(char::is_whitespace) {
        return false;
    }
    if let Some(rest) = token.strip_prefix("https://").or_else(|| token.strip_prefix("http://")) {
        return !rest.is_empty();
    }
    let host = token.split(['/', '?', '#']).next().unwrap_or(token);
    let labels: Vec<&str> = host.split('.').collect();
    let tld = labels.last().copied().unwrap_or("");
    labels.len() >= 2
        && labels.iter().all(|l| !l.is_empty() && l.chars().all(|c| c.is_alphanumeric() || c == '-'))
        && tld.chars().count() >= 2
        && tld.chars().all(char::is_alphabetic)
}


/// The window's width.
const WIDTH: f32 = 560.;
/// The field grows to this many lines, then scrolls.
const MAX_LINES: usize = 8;
/// How long "Saved to inbox" shows before the window goes.
const CONFIRMATION: Duration = Duration::from_millis(700);

/// The window that is open, if any, so the hotkey can close it again.
struct Open(WindowHandle<CaptureView>);
impl Global for Open {}

/// Whether a capture worker is running, so two saves do not start two.
static WORKER_RUNNING: AtomicBool = AtomicBool::new(false);

/// Opens the capture window, or closes it when it is already open.
pub fn toggle(cx: &mut App) {
    let open = cx.try_global::<Open>().map(|open| open.0);
    if let Some(open) = open
        && open.update(cx, |_, window, _| window.remove_window()).is_ok()
    {
        return;
    }
    if let Err(e) = open_window(cx) {
        eprintln!("brain: opening quick capture: {e:#}");
    }
}

fn open_window(cx: &mut App) -> anyhow::Result<()> {
    let mut store = Store::open_default()?;
    store.use_board(&BoardId::inbox())?;
    let display = display_under_pointer(cx).or_else(|| cx.primary_display());
    let screen = display.as_ref().map_or_else(|| Bounds::new(point(px(0.), px(0.)), size(px(1440.), px(900.))), |d| d.bounds());
    let window_size = size(px(WIDTH), px(estimated_height(1)));
    let origin = point(
        screen.origin.x + (screen.size.width - window_size.width) / 2.,
        screen.origin.y + screen.size.height / 4.,
    );
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(origin, window_size))),
        titlebar: None,
        focus: true,
        show: true,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        display_id: display.map(|d| d.id()),
        ..Default::default()
    };
    let opened = cx.open_window(options, |window, cx| {
        style::follow_saved_appearance(window, cx);
        cx.new(|cx| CaptureView::new(store, window, cx))
    });
    cx.spawn(async move |cx| match opened.await {
        Ok(handle) => {
            cx.update(|cx| cx.set_global(Open(handle)));
        }
        Err(e) => eprintln!("brain: opening quick capture: {e:#}"),
    })
    .detach();
    Ok(())
}

/// What the window's height would be for `lines` lines of text, before it is measured.
fn estimated_height(lines: usize) -> f32 {
    space::M * 2. + text::S.line * lines as f32 + space::S + text::XS.line
}

/// The display the pointer is on. GPUI reports the pointer only to a window,
/// and none of ours is open yet. Its display bounds all start at 0,0, so
/// macOS matches the pointer to a display, in the same global coordinates.
#[cfg(target_os = "macos")]
fn display_under_pointer(cx: &App) -> Option<std::rc::Rc<dyn gpui::PlatformDisplay>> {
    #[repr(C)]
    struct CGPoint {
        x: f64,
        y: f64,
    }
    unsafe extern "C" {
        fn CGEventCreate(source: *const std::ffi::c_void) -> *mut std::ffi::c_void;
        fn CGEventGetLocation(event: *const std::ffi::c_void) -> CGPoint;
        fn CFRelease(object: *const std::ffi::c_void);
        fn CGGetDisplaysWithPoint(point: CGPoint, max: u32, displays: *mut u32, count: *mut u32) -> i32;
    }
    // SAFETY: a null source asks for a fresh event holding the current pointer
    // position; the event is released once its location is read. The display
    // lookup writes at most one id, and `count` says whether it did.
    let id = unsafe {
        let event = CGEventCreate(std::ptr::null());
        if event.is_null() {
            return None;
        }
        let at = CGEventGetLocation(event);
        CFRelease(event);
        let (mut id, mut count) = (0, 0);
        if CGGetDisplaysWithPoint(at, 1, &mut id, &mut count) != 0 || count == 0 {
            return None;
        }
        id
    };
    cx.displays().into_iter().find(|d| u64::from(d.id()) == u64::from(id))
}

/// The display the pointer is on. gpui-pre-windows names a display by its
/// monitor handle, so the pointer's monitor is matched by that.
#[cfg(target_os = "windows")]
fn display_under_pointer(cx: &App) -> Option<std::rc::Rc<dyn gpui::PlatformDisplay>> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONULL, MonitorFromPoint};
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let mut at = POINT::default();
    // SAFETY: GetCursorPos writes the pointer's position into `at`, and
    // MonitorFromPoint only reads it.
    let monitor = unsafe {
        GetCursorPos(&mut at).ok()?;
        MonitorFromPoint(at, MONITOR_DEFAULTTONULL)
    };
    if monitor.is_invalid() {
        return None;
    }
    cx.displays().into_iter().find(|d| u64::from(d.id()) == monitor.0 as u64)
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn display_under_pointer(_: &App) -> Option<std::rc::Rc<dyn gpui::PlatformDisplay>> {
    None
}

/// Asks Windows 11 to round the window's corners, as macOS rounds the
/// panel's. Earlier Windows refuses, and the corners stay square.
#[cfg(target_os = "windows")]
fn round_corners(window: &Window) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute};
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return;
    };
    let preference = DWMWCP_ROUND;
    // SAFETY: the window is open, and the attribute is passed by pointer
    // with its own size.
    let rounded = unsafe {
        DwmSetWindowAttribute(
            HWND(handle.hwnd.get() as _),
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&raw const preference).cast(),
            size_of_val(&preference) as u32,
        )
    };
    rounded.ok();
}

/// The field and what follows a save.
pub struct CaptureView {
    store: Store,
    input: Entity<TextareaState>,
    saved: bool,
    /// The surface's measured height, to keep the confirmation as tall.
    height: Pixels,
    _subscriptions: Vec<Subscription>,
}

impl CaptureView {
    pub fn new(store: Store, window: &mut Window, cx: &mut Context<Self>) -> Self {
        // `Root` would paint the window opaque, and the surface's corners and
        // shadow need it clear; so the token lengths get their rem here instead.
        window.set_rem_size(px(style::BASE_REM));
        #[cfg(target_os = "windows")]
        round_corners(window);
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, MAX_LINES)
                .soft_wrap(true)
                .submit_on_enter(true)
                .placeholder("Capture a thought or paste a link…")
        });
        input.update(cx, |input, cx| input.focus(window, cx));
        let subscriptions = vec![
            cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| {
                // Shift+Enter makes a new line; the field reports it too.
                if let InputEvent::PressEnter { shift: false, .. } = event {
                    this.save(window, cx);
                }
            }),
            // Like Spotlight, it goes when the user turns elsewhere.
            cx.observe_window_activation(window, |_, window, _| {
                if !window.is_window_active() {
                    window.remove_window();
                }
            }),
        ];
        Self { store, input, saved: false, height: px(estimated_height(1)), _subscriptions: subscriptions }
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saved {
            return;
        }
        let text = self.input.read(cx).value();
        let made = match parse(&text) {
            Capture::Empty => return window.remove_window(),
            Capture::Link(url) => self.store.create_link(&url, None, "", None).map(|_| true),
            Capture::Note { title, body } => self.store.create_note(&title, &body, None).map(|_| false),
        };
        match made {
            Ok(link) => {
                if link {
                    self.start_capture_worker();
                }
                self.saved = true;
                cx.notify();
                cx.spawn_in(window, async move |_, cx| {
                    cx.background_executor().timer(CONFIRMATION).await;
                    cx.update(|window, _| window.remove_window()).ok();
                })
                .detach();
            }
            Err(e) => {
                eprintln!("brain: saving a capture: {e:#}");
                window.remove_window();
            }
        }
    }

    /// Fetches the new link's title and picture, the way the canvas does for a pasted one.
    fn start_capture_worker(&self) {
        // Tests finish captures by hand; a real worker would launch Chrome.
        if cfg!(test) || WORKER_RUNNING.swap(true, SeqCst) {
            return;
        }
        let dir = self.store.dir().to_path_buf();
        std::thread::spawn(move || {
            if let Err(e) = run_capture_worker(&dir) {
                eprintln!("brain: capture worker: {e:#}");
            }
            WORKER_RUNNING.store(false, SeqCst);
        });
    }

    fn cancel(&mut self, _: &Escape, window: &mut Window, _: &mut Context<Self>) {
        window.remove_window();
    }
}

impl Render for CaptureView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = style::colors(cx);
        let this = cx.entity();
        // Measures the surface, so the window can be as tall as its content.
        let measure = canvas(
            |bounds, _, _| bounds,
            move |_, bounds, window, cx| {
                let wanted = bounds.size.height;
                if (window.viewport_size().height - wanted).abs() > px(0.5) {
                    this.update(cx, |this, _| this.height = wanted);
                    window.defer(cx, move |window, _| window.resize(size(px(WIDTH), wanted)));
                }
            },
        )
        .absolute()
        .size_full();

        let body = if self.saved {
            div()
                .min_h(self.height - px(space::M * 2.))
                .flex()
                .items_center()
                .gap(len(space::XS))
                // Where the field's text was, so the check replaces it in place.
                .px(len(space::XS))
                .text_style(text::S)
                .text_color(c.neutral_10)
                .child(icon(ICON_CHECK, c.neutral_10))
                .child("Saved to inbox")
        } else {
            let hint = |keys: &'static str, label: &'static str| format!("{} {label}", crate::keys::label(keys));
            div()
                .flex()
                .flex_col()
                .gap(len(space::S))
                .child(Textarea::new(&self.input).appearance(false).text_style(text::S))
                .child(
                    div()
                        .flex()
                        .gap(len(space::M))
                        // Lines up with the field's own inset.
                        .px(len(space::XS))
                        .text_style(text::XS)
                        .font_weight(weight::REGULAR)
                        .text_color(c.neutral_7)
                        .child(hint("↩", "Save to inbox"))
                        .child(hint("⇧↩", "New line"))
                        .child(hint("⎋", "Cancel")),
                )
        };

        // The panel's own frame is the card, so this fills it and draws no edge.
        let content = div().relative().p(len(space::M)).child(body).child(measure);
        // GPUI cannot scale a native window, so the popup only fades in.
        let content = if cx.reduce_motion() {
            content.into_any_element()
        } else {
            content
                .with_animation(
                    "capture-enter",
                    Animation::new(motion::SMALL).with_easing(motion::small),
                    |el, t| el.opacity(t),
                )
                .into_any_element()
        };
        div()
            .id("capture")
            .size_full()
            .bg(c.popup)
            .font_family(cx.theme().font_family.clone())
            .text_color(c.neutral_10)
            .on_action(cx.listener(Self::cancel))
            .child(content)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{TestAppContext, VisualTestContext};
    use tempfile::TempDir;

    /// The window open on a fresh store, and a second connection to read it with.
    fn open(cx: &mut TestAppContext) -> (Entity<CaptureView>, Store, &mut VisualTestContext, TempDir) {
        cx.update(gpui_component::init);
        let dir = tempfile::tempdir().unwrap();
        let reader = Store::open(dir.path()).unwrap();
        let mut store = Store::open(dir.path()).unwrap();
        store.use_board(&BoardId::inbox()).unwrap();
        let (capture, cx) = cx.add_window_view(|window, cx| CaptureView::new(store, window, cx));
        cx.run_until_parked();
        (capture, reader, cx, dir)
    }

    fn titles(store: &Store) -> Vec<(String, String)> {
        store.inbox().unwrap().into_iter().map(|n| (n.title, n.body)).collect()
    }

    #[gpui::test]
    fn enter_saves_the_typed_note_to_the_inbox_and_shift_enter_makes_a_new_line(cx: &mut TestAppContext) {
        let (view, store, cx, _dir) = open(cx);
        cx.simulate_input("Buy milk");
        cx.simulate_keystrokes("shift-enter");
        cx.simulate_input("oat, not soy");
        cx.simulate_keystrokes("enter");
        assert_eq!(titles(&store), [("Buy milk".to_owned(), "oat, not soy".to_owned())]);
        assert!(view.read_with(cx, |v, _| v.saved));
    }

    #[gpui::test]
    fn enter_on_an_address_saves_a_link(cx: &mut TestAppContext) {
        let (_, store, cx, _dir) = open(cx);
        cx.simulate_input("example.com/x");
        cx.simulate_keystrokes("enter");
        let inbox = store.inbox().unwrap();
        assert_eq!(inbox.len(), 1);
        assert!(matches!(&inbox[0].kind, brain_core::NodeKind::Link { url, .. } if url == "https://example.com/x"));
    }

    #[gpui::test]
    fn escape_saves_nothing(cx: &mut TestAppContext) {
        let (view, store, cx, _dir) = open(cx);
        cx.simulate_input("never mind");
        cx.simulate_keystrokes("escape");
        assert!(store.inbox().unwrap().is_empty());
        assert!(!view.read_with(cx, |v, _| v.saved));
    }

    #[gpui::test]
    fn enter_on_an_empty_field_saves_nothing(cx: &mut TestAppContext) {
        let (_, store, cx, _dir) = open(cx);
        cx.simulate_input("  ");
        cx.simulate_keystrokes("enter");
        assert!(store.inbox().unwrap().is_empty());
    }

    fn note(title: &str, body: &str) -> Capture {
        Capture::Note { title: title.into(), body: body.into() }
    }

    #[test]
    fn whitespace_alone_is_empty() {
        assert_eq!(parse(""), Capture::Empty);
        assert_eq!(parse("  \n\t \n"), Capture::Empty);
    }

    #[test]
    fn the_first_line_is_the_title_and_the_rest_is_the_body() {
        assert_eq!(parse("  Buy milk \n\n eggs\nbread  \n"), note("Buy milk", "eggs\nbread"));
        assert_eq!(parse("\n\nJust a title"), note("Just a title", ""));
    }

    #[test]
    fn a_title_past_the_limit_breaks_at_a_word_and_the_rest_leads_the_body() {
        let words = "word ".repeat(30);
        let text = format!("{words}\nmore");
        let Capture::Note { title, body } = parse(&text) else { panic!("not a note") };
        assert_eq!(title, "word ".repeat(24).trim_end());
        assert_eq!(body, "word word word word word word\nmore");
    }

    #[test]
    fn a_title_with_no_space_to_break_at_is_cut_at_the_limit() {
        let text = "x".repeat(130);
        assert_eq!(parse(&text), note(&"x".repeat(120), &"x".repeat(10)));
    }

    #[test]
    fn a_single_address_is_a_link() {
        assert_eq!(parse(" https://example.com/a?b=1 \n"), Capture::Link("https://example.com/a?b=1".into()));
        assert_eq!(parse("http://localhost:3000"), Capture::Link("http://localhost:3000".into()));
        assert_eq!(parse("example.com/x"), Capture::Link("example.com/x".into()));
        assert_eq!(parse("docs.rs"), Capture::Link("docs.rs".into()));
    }

    #[test]
    fn prose_is_a_note_even_with_an_address_inside() {
        assert_eq!(parse("read https://example.com later"), note("read https://example.com later", ""));
        assert_eq!(parse("https://example.com\nwhy it matters"), note("https://example.com", "why it matters"));
        assert_eq!(parse("hello"), note("hello", ""));
        assert_eq!(parse("e.g."), note("e.g.", ""));
        assert_eq!(parse("3.14"), note("3.14", ""));
    }
}
