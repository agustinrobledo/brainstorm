//! Settings: a dialog over the canvas, opened with ⌘, or the bar's Settings
//! button. Sections down the left: Appearance (theme and background), Claude
//! (the CLI and the canvas's MCP connection) and Updates.

use crate::backdrop::{self, Backdrop, DarkTheme, Pattern};
use crate::camera::Camera;
use crate::canvas::Canvas;
use crate::claude_link::{self, Account, Cli, Link, Status};
use crate::style::{
    self, Appearance, Colors, ICON_CIRCLE_HALF, ICON_MOON, ICON_SUN, ICON_X, Typography as _, len, motion, space, text, weight,
};
use crate::toolbar::{control, icon, pressable};
use crate::updater::{self, Update};
use gpui::{
    Animation, AnimationExt as _, AppContext as _, Context, Div, InteractiveElement as _, IntoElement, MouseButton, ParentElement as _,
    SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, canvas, div, ease_out_quint,
    prelude::FluentBuilder as _, px,
};
use gpui_component::{ActiveTheme as _, ThemeMode};
use gpui_component::scroll::ScrollableElement as _;
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Section {
    Appearance,
    Claude,
    Updates,
}

impl Section {
    const ALL: [Section; 3] = [Section::Appearance, Section::Claude, Section::Updates];

    fn label(self) -> &'static str {
        match self {
            Section::Appearance => "Appearance",
            Section::Claude => "Claude",
            Section::Updates => "Updates",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Client {
    Code,
    Desktop,
}

/// The Claude section's view of the world. `None` while it is being looked up.
pub struct Settings {
    pub section: Section,
    pub claude: Option<Status>,
    /// The brain-mcp the app ships with, which the clients are pointed at.
    server: Option<PathBuf>,
    /// The client a connect or disconnect is running for.
    busy: Option<Client>,
    failure: Option<String>,
    /// The commands to connect by hand are shown.
    by_hand: bool,
    /// Claude Desktop reads its config at launch, so a change waits for a restart.
    desktop_changed: bool,
}

impl Settings {
    pub fn new(section: Section) -> Self {
        Self { section, claude: None, server: claude_link::bundled_server(), busy: None, failure: None, by_hand: false, desktop_changed: false }
    }
}

const WIDTH: f32 = 640.;
/// Fixed, so switching sections does not resize the dialog.
const HEIGHT: f32 = 480.;
const NAV_WIDTH: f32 = 168.;
/// How far the dialog rises into place as it opens.
const ENTER_RISE: f32 = 8.;

/// The Switch's track height, about a line of Body S: the theme's
/// controlSize XL (41) dwarfs the rows' text.
const SWITCH: f32 = space::M;

const INSTALL_GUIDE: &str = "https://docs.claude.com/en/docs/claude-code/setup";

impl Canvas {
    pub fn toggle_settings(&mut self, cx: &mut Context<Self>) {
        if self.settings.is_some() {
            self.close_settings(cx);
        } else {
            self.open_settings(Section::Appearance, cx);
        }
    }

    pub fn open_settings(&mut self, section: Section, cx: &mut Context<Self>) {
        self.close_popovers();
        self.settings = Some(Settings::new(section));
        if section == Section::Claude {
            self.probe_claude(cx);
        }
        cx.notify();
    }

    pub fn close_settings(&mut self, cx: &mut Context<Self>) {
        self.settings = None;
        cx.notify();
    }

    pub fn show_section(&mut self, section: Section, cx: &mut Context<Self>) {
        let Some(settings) = &mut self.settings else { return };
        settings.section = section;
        if section == Section::Claude && settings.claude.is_none() {
            self.probe_claude(cx);
        }
        cx.notify();
    }

    fn probe_claude(&mut self, cx: &mut Context<Self>) {
        if cfg!(test) {
            return;
        }
        let Some(settings) = &self.settings else { return };
        let server = settings.server.clone();
        let probed = cx.background_spawn(async move { claude_link::probe(server.as_deref()) });
        cx.spawn(async move |this, cx| {
            let status = probed.await;
            let _ = this.update(cx, |canvas, cx| {
                if let Some(settings) = &mut canvas.settings {
                    settings.claude = Some(status);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Opens a terminal that signs Claude Code in, and looks again once it is done.
    /// On macOS Terminal keeps the sign-in, so "Check again" looks instead.
    fn sign_in_claude(&mut self, cx: &mut Context<Self>) {
        let Some(Settings { claude: Some(Status { cli: Cli::Found { path, .. }, .. }), .. }) = &mut self.settings else { return };
        let path = path.clone();
        let work = cx.background_spawn(async move {
            if let Some(mut console) = claude_link::sign_in(&path)? {
                console.wait()?;
            }
            anyhow::Ok(())
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |canvas, cx| {
                if let (Err(e), Some(settings)) = (result, &mut canvas.settings) {
                    settings.failure = Some(format!("{e:#}"));
                }
                canvas.probe_claude(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Points `client` at this app's brain-mcp, or takes it away.
    fn set_link(&mut self, client: Client, connect: bool, cx: &mut Context<Self>) {
        let Some(settings) = &mut self.settings else { return };
        let (Some(server), Some(Status { cli, .. })) = (settings.server.clone(), &settings.claude) else { return };
        let cli = match cli {
            Cli::Found { path, .. } => Some(path.clone()),
            Cli::Missing => None,
        };
        settings.busy = Some(client);
        settings.failure = None;
        cx.notify();
        let work = cx.background_spawn(async move {
            match (client, connect, cli) {
                (Client::Code, true, Some(cli)) => claude_link::connect_code(&cli, &server),
                (Client::Code, false, Some(cli)) => claude_link::disconnect_code(&cli),
                (Client::Code, _, None) => Err(anyhow::anyhow!("Claude Code is not installed")),
                (Client::Desktop, true, _) => claude_link::connect_desktop(&server),
                (Client::Desktop, false, _) => claude_link::disconnect_desktop(),
            }
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |canvas, cx| {
                let Some(settings) = &mut canvas.settings else { return };
                settings.busy = None;
                match result {
                    Ok(()) => settings.desktop_changed |= client == Client::Desktop,
                    Err(e) => {
                        settings.failure = Some(format!("{e:#}"));
                        settings.by_hand = true;
                    }
                }
                canvas.probe_claude(cx);
                cx.notify();
            });
        })
        .detach();
    }
}

pub fn render(settings: &Settings, cx: &mut Context<Canvas>) -> impl IntoElement {
    let c = style::colors(cx);
    let (update, _) = updater::state(cx);
    let update_waiting = matches!(update, Update::Available(_) | Update::Ready(_));

    let nav = div()
        .w(px(NAV_WIDTH))
        .flex_none()
        .flex()
        .flex_col()
        .gap(len(space::XXS))
        .p(len(space::XS))
        .bg(c.neutral_1)
        .child(div().px(len(space::XS)).py(len(space::XXS)).text_style(text::M).font_weight(weight::MEDIUM).child("Settings"))
        .children(Section::ALL.into_iter().map(|section| {
            control(SharedString::from(format!("settings-{}", section.label())), &c, cx, move |canvas, _, cx| {
                canvas.show_section(section, cx)
            })
            .when(settings.section == section, |el| el.bg(c.neutral_3))
            .child(div().flex_1().child(section.label()))
            .when(section == Section::Updates && update_waiting, |el| el.child(dot(&c)))
        }));

    let body = match settings.section {
        Section::Appearance => div().flex().flex_col().gap(len(space::M)).child(appearance(&c, cx)).child(backdrops(&c, cx)),
        Section::Claude => claude(settings, &c, cx),
        Section::Updates => updates(&c, cx),
    };
    let content = div()
        .id("settings-content")
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(len(space::M))
        .p(len(space::M))
        .overflow_y_scrollbar()
        .child(div().text_style(text::M).font_weight(weight::MEDIUM).child(settings.section.label()))
        .child(body);

    // Positioned by a wrapper: the control's own `top` is its press offset.
    let close = div().absolute().top(len(space::S)).right(len(space::S)).child(
        control("settings-close", &c, cx, |canvas, _, cx| canvas.close_settings(cx)).child(icon(ICON_X, c.neutral_10)),
    );

    let dialog = div()
        .id("settings")
        .relative()
        .w(px(WIDTH))
        .h(px(HEIGHT))
        .flex()
        .overflow_hidden()
        .rounded(len(style::RADII.m))
        .bg(c.popup)
        .shadow(style::shadow_m(&c))
        .text_style(text::S)
        .text_color(c.neutral_10)
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(nav)
        .child(content)
        .child(close);
    let dialog = if cx.reduce_motion() {
        dialog.into_any_element()
    } else {
        dialog
            .with_animation(
                "settings-enter",
                Animation::new(motion::LARGE).with_easing(ease_out_quint()),
                |el, t| el.opacity(t).top(px(ENTER_RISE * (1.0 - t))),
            )
            .into_any_element()
    };

    div()
        .absolute()
        .inset_0()
        .occlude()
        .flex()
        .items_center()
        .justify_center()
        .bg(c.backdrop)
        .on_mouse_down(MouseButton::Left, cx.listener(|canvas, _, _, cx| canvas.close_settings(cx)))
        .child(dialog)
}

fn dot(c: &Colors) -> Div {
    div().flex_none().size(len(6.)).rounded_full().bg(c.color_1)
}

fn heading(name: &'static str, c: &Colors) -> Div {
    div().text_style(text::XS).font_weight(weight::MEDIUM).text_color(c.neutral_7).child(name)
}

fn muted(text_: impl Into<SharedString>, c: &Colors) -> Div {
    div().text_style(text::XS).text_color(c.neutral_7).child(text_.into())
}

/// A row of a section: what it is on the left, its state or action on the right.
fn row(label: impl Into<SharedString>, c: &Colors) -> Div {
    div()
        .flex()
        .items_center()
        .gap(len(space::S))
        .min_h(len(space::L))
        .child(div().flex_1().min_w_0().text_color(c.neutral_10).child(label.into()))
}

/// The theme's Button: primary on color-1, secondary on neutral-3. A
/// disabled one takes no presses.
fn button(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    primary: bool,
    enabled: bool,
    c: &Colors,
    cx: &mut Context<Canvas>,
    on_click: impl Fn(&mut Canvas, &mut Context<Canvas>) + 'static,
) -> Stateful<Div> {
    let (fill, ink) = if primary { (c.color_1, c.on_color_1) } else { (c.neutral_3, c.neutral_10) };
    let id: SharedString = id.into();
    let button = pressable(id, c, cx, move |canvas, _, cx| {
        if enabled {
            on_click(canvas, cx)
        }
    })
    .flex_none()
    .bg(fill)
    .text_color(ink)
    .whitespace_nowrap()
    .child(label.into());
    if enabled { button.hover(|el| el.opacity(0.88)) } else { button.opacity(style::DIM_OPACITY * 2.).cursor_default() }
}

/// The theme's Switch at track height `SWITCH`: color-1 when on, neutral-4
/// when off, a neutral-1 thumb.
fn switch(
    id: impl Into<SharedString>,
    on: bool,
    enabled: bool,
    c: &Colors,
    cx: &mut Context<Canvas>,
    on_toggle: impl Fn(&mut Canvas, &mut Context<Canvas>) + 'static,
) -> Stateful<Div> {
    let inset = SWITCH / 8.;
    let thumb = SWITCH * 0.75;
    let id: SharedString = id.into();
    div()
        .id(id)
        .flex_none()
        .relative()
        .w(px(SWITCH * 1.75))
        .h(px(SWITCH))
        .rounded_full()
        .bg(if on { c.color_1 } else { c.neutral_4 })
        .when(enabled, |el| el.cursor_pointer())
        .when(!enabled, |el| el.opacity(style::DIM_OPACITY * 2.))
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
        })
        .on_click(cx.listener(move |canvas, _, _, cx| {
            if enabled {
                on_toggle(canvas, cx)
            }
        }))
        .child(
            div()
                .absolute()
                .top(px(inset))
                .left(px(inset + if on { thumb } else { 0. }))
                .size(px(thumb))
                .rounded_full()
                .bg(c.neutral_1),
        )
}

fn claude(settings: &Settings, c: &Colors, cx: &mut Context<Canvas>) -> Div {
    let Some(status) = &settings.claude else {
        return div().child(muted("Looking for Claude…", c));
    };

    let cli = match &status.cli {
        Cli::Missing => div()
            .flex()
            .flex_col()
            .gap(len(space::XS))
            .child(div().child("Claude Code isn't installed. Ask Claude and the canvas connection need it."))
            .child(div().flex().child(button("claude-install", "Install guide", false, true, c, cx, |_, cx| cx.open_url(INSTALL_GUIDE)))),
        Cli::Found { path, version, account } => {
            let account_row = match account {
                Account::SignedIn(who) => row("Account", c).child(div().text_color(c.neutral_7).child(who.clone())),
                Account::SignedOut => row("Account", c).child(div().text_color(c.error).child("Not signed in")),
            };
            div()
                .flex()
                .flex_col()
                .child(row("Version", c).child(div().text_color(c.neutral_7).child(version.clone())))
                .child(account_row)
                .when(matches!(account, Account::SignedOut), |el| {
                    el.child(muted("Ask Claude needs Claude Code signed in to your Claude account.", c)).child(
                        div()
                            .flex()
                            .gap(len(space::XS))
                            .py(len(space::XXS))
                            .child(button("claude-sign-in", "Sign in", true, true, c, cx, |canvas, cx| canvas.sign_in_claude(cx)))
                            .child(button("claude-check", "Check again", false, true, c, cx, |canvas, cx| canvas.probe_claude(cx))),
                    )
                })
                .child(muted(path.display().to_string(), c))
        }
    };

    let link_row = |client: Client, name: &'static str, link: &Link, cx: &mut Context<Canvas>| {
        let detail = match link {
            Link::Absent => Some("Not installed".to_owned()),
            Link::Elsewhere(command) => Some(format!("Uses another copy: {command}")),
            Link::Connected | Link::Disconnected => None,
        };
        let on = matches!(link, Link::Connected);
        let enabled = settings.server.is_some() && settings.busy.is_none() && !matches!(link, Link::Absent);
        div()
            .flex()
            .items_center()
            .gap(len(space::S))
            .min_h(len(space::L))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(name)
                    .children(detail.map(|d| div().text_style(text::XS).text_color(c.neutral_7).truncate().child(d))),
            )
            .child(switch(format!("claude-link-{client:?}"), on, enabled, c, cx, move |canvas, cx| canvas.set_link(client, !on, cx)))
    };

    let connection = div()
        .flex()
        .flex_col()
        .gap(len(space::XXS))
        .child(heading("Canvas access", c))
        .child(muted("Lets Claude search your boards and add notes to them through the brainstorm MCP server.", c))
        .child(link_row(Client::Code, "Claude Code", &status.code, cx))
        .child(link_row(Client::Desktop, "Claude Desktop", &status.desktop, cx))
        .when(settings.server.is_none(), |el| el.child(muted("brain-mcp isn't next to this app. Build it with scripts/bundle.sh.", c)))
        .when(settings.busy.is_some(), |el| el.child(muted("Updating the connection…", c)))
        .when(settings.desktop_changed, |el| el.child(muted("Restart Claude Desktop to apply.", c)))
        .children(settings.failure.as_ref().map(|f| div().text_style(text::XS).text_color(c.error).child(f.clone())))
        .children(settings.server.as_ref().map(|server| by_hand(settings, status, server, c, cx)));

    div()
        .flex()
        .flex_col()
        .gap(len(space::M))
        .child(div().flex().flex_col().gap(len(space::XXS)).child(heading("Claude Code", c)).child(cli))
        .child(connection)
}

/// The commands that connect each client without the switches, for when a
/// switch fails or the app can't reach the client's settings.
fn by_hand(settings: &Settings, status: &Status, server: &std::path::Path, c: &Colors, cx: &mut Context<Canvas>) -> Div {
    let label = if settings.by_hand { "Hide the commands" } else { "Connect by hand" };
    let toggle = button("claude-by-hand", label, false, true, c, cx, |canvas, cx| {
        if let Some(settings) = &mut canvas.settings {
            settings.by_hand = !settings.by_hand;
            cx.notify();
        }
    });
    let mut el = div().flex().flex_col().items_start().gap(len(space::XS)).pt(len(space::XS)).child(toggle);
    if !settings.by_hand {
        return el;
    }
    if let Cli::Found { path, .. } = &status.cli {
        let shell = if cfg!(windows) { "PowerShell" } else { "Terminal" };
        el = el
            .child(muted(format!("Claude Code: run this in {shell}."), c))
            .child(snippet("claude-copy-code", claude_link::code_command(path, server), c, cx));
    }
    if let Some(config) = &status.desktop_config {
        el = el
            .child(muted(format!("Claude Desktop: add this to {}, then restart Claude Desktop.", config.display()), c))
            .child(snippet("claude-copy-desktop", claude_link::desktop_entry(server), c, cx));
    }
    el
}

/// Text to paste somewhere else, in the monospace face, with a button that copies it.
fn snippet(id: &'static str, text_: String, c: &Colors, cx: &mut Context<Canvas>) -> Div {
    let copied = text_.clone();
    div()
        .w_full()
        .flex()
        .items_start()
        .gap(len(space::XS))
        .p(len(space::XS))
        .rounded(len(style::RADII.s))
        .border_1()
        .border_color(c.neutral_4)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_style(text::XS)
                .font_family(cx.theme().mono_font_family.clone())
                .text_color(c.neutral_10)
                .child(text_),
        )
        .child(button(id, "Copy", false, true, c, cx, move |_, cx| {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(copied.clone()))
        }))
}

fn updates(c: &Colors, cx: &mut Context<Canvas>) -> Div {
    let (update, installed) = updater::state(cx);
    let update = update.clone();
    let check = |label: &'static str, cx: &mut Context<Canvas>| {
        button("update-check", label, false, true, c, cx, |_, cx| {
            updater::check(cx);
            cx.notify();
        })
    };
    let (line, action): (SharedString, Option<Stateful<Div>>) = match &update {
        Update::Idle => ("".into(), Some(check("Check for updates", cx))),
        Update::Checking => ("Checking…".into(), None),
        Update::UpToDate => ("Brainstorm is up to date.".into(), Some(check("Check again", cx))),
        Update::Available(r) if installed => (
            format!("Version {} is available.", r.version).into(),
            Some(button("update-install", "Update", true, true, c, cx, |_, cx| {
                updater::install(cx);
                cx.notify();
            })),
        ),
        Update::Available(r) => (
            format!("Version {} is available. This build runs outside an app bundle, so it doesn't update itself.", r.version).into(),
            None,
        ),
        Update::Installing(r) => (format!("Installing {}…", r.version).into(), None),
        Update::Ready(r) => (
            format!("Version {} is installed. Restart to use it.", r.version).into(),
            Some(button("update-restart", "Restart", true, true, c, cx, |_, cx| updater::restart(cx))),
        ),
        Update::Failed(e) => (e.clone().into(), Some(check("Try again", cx))),
    };
    let failed = matches!(update, Update::Failed(_));
    div()
        .flex()
        .flex_col()
        .gap(len(space::XXS))
        .child(row(format!("Brainstorm {}", updater::VERSION), c).children(action))
        .when(!line.is_empty(), |el| el.child(div().text_color(if failed { c.error } else { c.neutral_7 }).child(line)))
        .child(muted("Checks GitHub for a new version at launch and once a day.", c))
}

/// How tall a backdrop's preview is.
const SWATCH_HEIGHT: f32 = 40.;

/// The dark themes, then the patterns: a row of tiles each, every tile a
/// live preview of the canvas with that choice and the other one as it is
/// now. A dark theme's tile is drawn in dark mode whatever the window is, and
/// shows a card on its page.
fn backdrops(c: &Colors, cx: &mut Context<Canvas>) -> Div {
    let chosen = backdrop::chosen(cx);
    let mut themes = Vec::new();
    for dark_theme in DarkTheme::ALL {
        let pick = Backdrop { dark_theme, ..chosen };
        themes.push(swatch(dark_theme.label(), pick, ThemeMode::Dark, true, chosen.dark_theme == dark_theme, c, cx));
    }
    let mode = cx.theme().mode;
    let mut patterns = Vec::new();
    for pattern in Pattern::ALL {
        let pick = Backdrop { pattern, ..chosen };
        patterns.push(swatch(pattern.label(), pick, mode, false, chosen.pattern == pattern, c, cx));
    }
    let row = |tiles: Vec<gpui::AnyElement>| div().flex().gap(len(space::XXS)).children(tiles);
    div()
        .flex()
        .flex_col()
        .gap(len(space::XXS))
        .child(heading("Dark theme", c))
        .child(row(themes))
        .child(heading("Pattern", c))
        .child(row(patterns))
}

/// A tile that picks `pick`: its preview over its name, ringed in color-1
/// when chosen. `mode` is the one the preview is drawn in, and `card` puts a
/// card on the page.
fn swatch(
    label: &'static str,
    pick: Backdrop,
    mode: ThemeMode,
    card: bool,
    chosen: bool,
    c: &Colors,
    cx: &mut Context<Canvas>,
) -> gpui::AnyElement {
    let look = style::colors_for(mode, pick, style::accent(cx));
    let preview = canvas(|_, _, _| {}, move |bounds, _, window, _| {
        let camera = Camera { offset: gpui::point(px(-7.), px(-5.)), zoom: 0.5 };
        backdrop::paint(pick, &camera, bounds, &look, window);
        if card {
            let (w, h) = (bounds.size.width * 0.4, bounds.size.height * 0.45);
            let at = gpui::Bounds::new(bounds.origin + gpui::point(bounds.size.width * 0.3, bounds.size.height * 0.28), gpui::size(w, h));
            window.paint_quad(gpui::fill(at, look.popup).corner_radii(px(3.)));
        }
    })
    .size_full();
    pressable(SharedString::from(label), c, cx, move |_, window, cx| {
        backdrop::choose(pick, window, cx);
        cx.notify();
    })
    .flex_1()
    .min_w_0()
    .flex_col()
    .items_stretch()
    .gap(len(space::XXS))
    .p(len(space::XXS))
    .hover(|el| el.bg(c.neutral_3))
    .child(
        div()
            .h(px(SWATCH_HEIGHT))
            .rounded(len(style::RADII.s))
            .overflow_hidden()
            .border_1()
            .border_color(c.neutral_4)
            .when(chosen, |el| el.shadow(vec![style::ring(c.color_1)]))
            .child(preview),
    )
    .child(div().text_style(text::XS).text_center().truncate().child(label))
    .into_any_element()
}

/// A single-choice Toggle group: toolbar controls with XXS between them,
/// the chosen appearance pressed (neutral-3).
fn appearance(c: &Colors, cx: &mut Context<Canvas>) -> Div {
    let chosen = style::appearance(cx);
    let mut option = |id: &'static str, label: &'static str, path, choice: Appearance| {
        control(id, c, cx, move |_, window, cx| {
            style::choose_appearance(choice, window, cx);
            cx.notify();
        })
        .flex_1()
        .justify_center()
        .when(chosen == choice, |el| el.bg(c.neutral_3))
        .child(icon(path, c.neutral_10))
        .child(label)
    };
    let options = [
        option("theme-system", "System", ICON_CIRCLE_HALF, Appearance::System),
        option("theme-light", "Light", ICON_SUN, Appearance::Light),
        option("theme-dark", "Dark", ICON_MOON, Appearance::Dark),
    ];
    div()
        .flex()
        .flex_col()
        .gap(len(space::XXS))
        .child(heading("Appearance", c))
        .child(div().flex().gap(len(space::XXS)).children(options))
}
