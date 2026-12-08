use crate::canvas::Canvas;
use brain_core::{Node, NodeId};
use gpui::{AppContext as _, Context, Entity, Subscription, Task, Window};
use gpui_component::input::{InputEvent, InputState, TextareaState};

#[derive(Clone, Copy, PartialEq)]
pub enum Field {
    Title,
    Body,
}

/// The one node being edited. Its inputs own the text until it is flushed to
/// the store; `dirty_*` say which fields hold edits the store has not seen, so
/// a reload can refresh the clean field and must leave the dirty one alone.
pub struct Editor {
    pub id: NodeId,
    pub title: Entity<InputState>,
    pub body: Entity<TextareaState>,
    dirty_title: bool,
    dirty_body: bool,
    /// Replacing this cancels the previous timer: that is the debounce.
    pub pending_save: Option<Task<()>>,
    _subscriptions: [Subscription; 2],
}

impl Editor {
    pub fn new(node: &Node, window: &mut Window, cx: &mut Context<Canvas>) -> Self {
        let title = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Title").default_value(node.title.clone())
        });
        let body = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder("Write in markdown…")
                .default_value(node.body.clone())
        });
        let _subscriptions = [
            cx.subscribe_in(&title, window, |canvas, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => canvas.editor_changed(Field::Title, window, cx),
                InputEvent::PressEnter { .. } => canvas.title_entered(window, cx),
                _ => {}
            }),
            cx.subscribe_in(&body, window, |canvas, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    canvas.editor_changed(Field::Body, window, cx);
                }
            }),
        ];
        Self {
            id: node.id.clone(),
            title,
            body,
            dirty_title: false,
            dirty_body: false,
            pending_save: None,
            _subscriptions,
        }
    }

    pub fn mark_dirty(&mut self, field: Field) {
        match field {
            Field::Title => self.dirty_title = true,
            Field::Body => self.dirty_body = true,
        }
    }

    /// The edited fields, each `Some` only if it changed since the last call.
    pub fn take_changes(&mut self, cx: &Context<Canvas>) -> (Option<String>, Option<String>) {
        let title = std::mem::take(&mut self.dirty_title)
            .then(|| self.title.read(cx).value().to_string());
        let body =
            std::mem::take(&mut self.dirty_body).then(|| self.body.read(cx).value().to_string());
        (title, body)
    }

    pub fn is_blank(&self, cx: &Context<Canvas>) -> bool {
        self.title.read(cx).value().trim().is_empty() && self.body.read(cx).value().trim().is_empty()
    }

    /// Adopts another process's edit of a field the user has not touched.
    pub fn adopt_foreign(&mut self, node: &Node, window: &mut Window, cx: &mut Context<Canvas>) {
        if !self.dirty_title && self.title.read(cx).value() != node.title {
            self.title.update(cx, |s, cx| s.set_value(node.title.clone(), window, cx));
        }
        if !self.dirty_body && self.body.read(cx).value() != node.body {
            self.body.update(cx, |s, cx| s.set_value(node.body.clone(), window, cx));
        }
    }

    /// Selects the whole title, so typing replaces it.
    pub fn select_title(&self, cx: &mut Context<Canvas>) {
        self.title.update(cx, |s, cx| {
            let all = 0..s.value().len();
            s.set_selections(vec![(all, false)], cx);
        });
    }

    pub fn focus(&self, field: Field, window: &mut Window, cx: &mut Context<Canvas>) {
        match field {
            Field::Title => self.title.update(cx, |s, cx| s.focus(window, cx)),
            Field::Body => self.body.update(cx, |s, cx| s.focus(window, cx)),
        }
    }
}
