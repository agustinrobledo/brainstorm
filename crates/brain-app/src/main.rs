mod camera;
mod canvas;
mod edges;
mod editor;
mod interaction;
mod node_view;
mod palette;
mod style;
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
    gpui_platform::application().run(|cx: &mut App| {
        gpui_component::init(cx);
        Theme::change(ThemeMode::Dark, None, cx);
        canvas::bind_keys(cx);
        cx.bind_keys([KeyBinding::new("cmd-q", Quit, None)]);
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.on_window_closed(|cx, _| cx.quit()).detach();

        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(1280.), px(820.)),
                cx,
            ))),
            titlebar: Some(TitlebarOptions {
                title: Some("Second Brain".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        let opened = cx.open_window(options, |window, cx| {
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
