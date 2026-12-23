#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

mod activity;
mod app_menu;
mod align;
mod block_editor;
mod blocks;
mod boards;
mod bottom_bar;
mod card_text;
mod cover_colors;
mod camera;
mod canvas;
mod capture;
mod edges;
mod editor;
mod history;
mod inbox;
mod interaction;
mod keys;
mod kind;
mod menus;
mod minimap;
mod arrange;
mod ask_field;
mod backdrop;
mod bruma;
mod node_view;
mod selection_bar;
mod shape;
mod tools;
mod trays;
mod palette;
mod style;
mod settings;
mod think;
mod updater;
mod claude_link;
mod toolbar;
mod trash;
mod trip;
mod views;
mod top_bar;
mod zen;
mod zoomed;

use brain_core::Store;
use canvas::Canvas;
use global_hotkey::{
    GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState,
    hotkey::{Code, HotKey, Modifiers},
};
use gpui::{
    App, AppContext as _, Bounds, Global, TitlebarOptions, WindowBounds, WindowHandle, WindowOptions, px,
    size,
};
use gpui_component::{Root, Theme, ThemeMode};
use std::time::Duration;

/// The canvas window, so a click on the Dock icon can find or remake it.
struct MainWindow(WindowHandle<Root>);
impl Global for MainWindow {}

/// How often the hotkey's events are collected; GPUI has no hotkey of its own.
const HOTKEY_POLL: Duration = Duration::from_millis(50);

/// Set to open the quick capture window at launch, for checking it without the hotkey.
const OPEN_CAPTURE_ENV: &str = "BRAIN_OPEN_CAPTURE";

fn main() {
    let app = gpui_platform::application().with_assets(style::Assets);
    app.on_reopen(|cx| {
        // The app outlives its window, as on macOS generally; the Dock brings it back.
        match cx.try_global::<MainWindow>().map(|main| main.0) {
            Some(main) if main.update(cx, |_, window, _| window.activate_window()).is_ok() => {}
            _ => open_main_window(cx),
        }
        cx.activate(true);
    });
    app.run(|cx: &mut App| {
        gpui_component::init(cx);
        Theme::change(ThemeMode::Dark, None, cx);
        style::install(cx);
        canvas::bind_keys(cx);
        block_editor::bind_keys(cx);
        menus::install(cx);

        updater::start(cx);
        open_main_window(cx);
        listen_for_capture_hotkey(cx);
        std::thread::spawn(back_up_daily);
        if std::env::var_os(OPEN_CAPTURE_ENV).is_some() {
            capture::toggle(cx);
        }
        cx.activate(true);
    });
}

fn open_main_window(cx: &mut App) {
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(1280.), px(820.)), cx))),
        // Narrower, a long board name, the search field, the trays and the
        // window buttons no longer fit side by side.
        window_min_size: Some(size(px(780.), px(480.))),
        // The app draws its own title bar (top_bar.rs) and moves the window itself.
        titlebar: Some(TitlebarOptions {
            title: Some("Brainstorm".into()),
            appears_transparent: true,
            traffic_light_position: Some(top_bar::traffic_lights()),
        }),
        app_owns_titlebar_drag: true,
        ..Default::default()
    };
    let opened = cx.open_window(options, |window, cx| {
        // The first launch after the old Appearance setting reads the window's appearance once.
        style::wear_saved_theme(window, cx);
        minimap::load(cx);
        let store = Store::open_default().expect("opening the brain database");
        let view = cx.new(|cx| Canvas::new(store, window, cx).expect("loading the graph"));
        cx.new(|cx| Root::new(view, window, cx))
    });
    cx.spawn(async move |cx| match opened.await {
        Ok(handle) => {
            cx.update(|cx| cx.set_global(MainWindow(handle)));
        }
        Err(e) => eprintln!("brain: opening the window: {e:#}"),
    })
    .detach();
}

/// How often the backup thread checks whether today's copy exists.
const BACKUP_CHECK: Duration = Duration::from_secs(60 * 60);

/// Copies the database once a day for as long as the app runs, on its own
/// connection so a copy never holds up the canvas.
fn back_up_daily() {
    let store = match Store::open_default() {
        Ok(store) => store,
        Err(e) => return eprintln!("brain: opening the database for backups: {e:#}"),
    };
    loop {
        if let Err(e) = store.back_up() {
            eprintln!("brain: backing up the database: {e:#}");
        }
        std::thread::sleep(BACKUP_CHECK);
    }
}

/// Registers ⌃⌥Space system-wide and opens quick capture when it is pressed.
/// A key another app already holds is logged, and the app carries on without it.
fn listen_for_capture_hotkey(cx: &mut App) {
    let hotkey = HotKey::new(Some(Modifiers::CONTROL | Modifiers::ALT), Code::Space);
    let registered = GlobalHotKeyManager::new().and_then(|manager| manager.register(hotkey).map(|()| manager));
    let manager = match registered {
        Ok(manager) => manager,
        Err(e) => return eprintln!("brain: registering the quick capture hotkey: {e}"),
    };
    cx.spawn(async move |cx| {
        // Registered keys stop working with the manager, so it lives as long as the loop.
        let _manager = manager;
        loop {
            cx.background_executor().timer(HOTKEY_POLL).await;
            while let Ok(event) = GlobalHotKeyEvent::receiver().try_recv() {
                if event.id() == hotkey.id() && event.state() == HotKeyState::Pressed {
                    cx.update(capture::toggle);
                }
            }
        }
    })
    .detach();
}
