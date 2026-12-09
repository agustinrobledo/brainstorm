mod activity;
mod block_editor;
mod blocks;
mod boards;
mod bottom_bar;
mod card_text;
mod camera;
mod canvas;
mod edges;
mod editor;
mod history;
mod inbox;
mod interaction;
mod kind;
mod arrange;
mod ask_field;
mod backdrop;
mod node_view;
mod palette;
mod style;
mod think;
mod toolbar;
mod trip;
mod top_bar;
mod zen;
mod zoomed;

use brain_core::Store;
use canvas::Canvas;
use gpui::{
    App, AppContext as _, Bounds, KeyBinding, TitlebarOptions, WindowBounds, WindowOptions,
    actions, px, size,
};
use gpui_component::{Root, Theme, ThemeMode};

actions!(app, [Quit]);

fn main() {
    gpui_platform::application().with_assets(style::Assets).run(|cx: &mut App| {
        gpui_component::init(cx);
        Theme::change(ThemeMode::Dark, None, cx);
        style::install(cx);
        canvas::bind_keys(cx);
        block_editor::bind_keys(cx);
        cx.bind_keys([KeyBinding::new("cmd-q", Quit, None)]);
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.on_window_closed(|cx, _| cx.quit()).detach();

        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(1280.), px(820.)),
                cx,
            ))),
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
            // Following the system needs the window's appearance.
            style::follow_saved_appearance(window, cx);
            let store = Store::open_default().expect("opening the brain database");
            let view = cx.new(|cx| Canvas::new(store, window, cx).expect("loading the graph"));
            cx.new(|cx| Root::new(view, window, cx))
        });
        cx.spawn(async move |_| {
            if let Err(e) = opened.await {
                eprintln!("brain: opening the window: {e:#}");
            }
        })
        .detach();
        cx.activate(true);
    });
}
