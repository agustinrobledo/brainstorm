use gpui::*;
use gpui_component::{Root, input::{Textarea, TextareaState}};

struct Spike { input: Entity<TextareaState> }
impl Render for Spike {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().p_4().child(Textarea::new(&self.input).h(px(300.)))
    }
}
fn main() {
    gpui_platform::application().run(|cx: &mut App| {
        gpui_component::init(cx);
        cx.open_window(WindowOptions::default(), |window, cx| {
            let input = cx.new(|cx| TextareaState::new(window, cx));
            let view = cx.new(|_| Spike { input });
            cx.new(|cx| Root::new(view, window, cx))
        }).detach();
        cx.activate(true);
    });
}
