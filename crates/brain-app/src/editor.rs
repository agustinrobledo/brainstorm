use crate::block_editor::{BlockEditor, BlockEditorEvent};
use crate::canvas::Canvas;
use brain_core::{Node, NodeId, NodeKind};
use gpui::{AppContext as _, Context, Entity, Subscription, Task, Window};
use gpui_component::input::{InputEvent, InputState};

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
    pub body: Entity<BlockEditor>,
    /// The stored body the blocks were last read from or written to. The blocks
    /// write normalized markdown, so comparing theirs with the store's would
    /// take a note that was merely opened for one edited elsewhere.
    stored_body: String,
    dirty_title: bool,
    dirty_body: bool,
    /// Replacing this cancels the previous timer: that is the debounce.
    pub pending_save: Option<Task<()>>,
    _subscriptions: [Subscription; 2],
}

/// Whether the title is edited as the first row of the body instead of in
/// an input of its own.
fn title_in_body(kind: &NodeKind) -> bool {
    *kind == NodeKind::Note
}

impl Editor {
    pub fn new(node: &Node, window: &mut Window, cx: &mut Context<Canvas>) -> Self {
        // A note's title is the first row of its body, and the keys between
        // the two are the block editor's.
        let in_body = title_in_body(&node.kind);
        let title = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(if in_body { "Untitled" } else { "Title" })
                .default_value(node.title.clone())
        });
        let body = cx.new(|cx| {
            let mut blocks = BlockEditor::new(&node.body, in_body.then(|| title.clone()), window, cx);
            blocks.set_cover(node.cover.as_deref(), cx);
            blocks
        });
        let _subscriptions = [
            cx.subscribe_in(&title, window, move |canvas, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => canvas.editor_changed(Field::Title, window, cx),
                InputEvent::PressEnter { .. } if !in_body => canvas.title_entered(window, cx),
                _ => {}
            }),
            cx.subscribe_in(&body, window, |canvas, _, event: &BlockEditorEvent, window, cx| {
                let field = match event {
                    BlockEditorEvent::Changed => Field::Body,
                    BlockEditorEvent::TitleChanged => Field::Title,
                    BlockEditorEvent::AddImages { after, images } => {
                        return canvas.add_body_images(*after, images, window, cx);
                    }
                    BlockEditorEvent::SetCover(picture) => {
                        return canvas.set_cover(picture.as_deref(), window, cx);
                    }
                    BlockEditorEvent::OpenLink { title, label, bounds } => {
                        let ghost = crate::trip::Ghost { label: label.clone(), from: *bounds };
                        return canvas.open_link(title, Some(ghost), window, cx);
                    }
                };
                canvas.editor_changed(field, window, cx)
            }),
        ];
        Self {
            id: node.id.clone(),
            title,
            body,
            stored_body: node.body.clone(),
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
        let body = std::mem::take(&mut self.dirty_body).then(|| self.body.read(cx).markdown());
        if let Some(body) = &body {
            self.stored_body.clone_from(body);
        }
        (title, body)
    }

    pub fn is_blank(&self, cx: &Context<Canvas>) -> bool {
        self.title.read(cx).value().trim().is_empty() && self.body.read(cx).markdown().is_empty()
    }

    /// Adopts another process's edit of a field the user has not touched.
    pub fn adopt_foreign(&mut self, node: &Node, window: &mut Window, cx: &mut Context<Canvas>) {
        self.body.update(cx, |blocks, cx| blocks.set_cover(node.cover.as_deref(), cx));
        if !self.dirty_title && self.title.read(cx).value() != node.title {
            self.title.update(cx, |s, cx| s.set_value(node.title.clone(), window, cx));
        }
        if !self.dirty_body && self.stored_body != node.body {
            self.stored_body.clone_from(&node.body);
            self.body.update(cx, |blocks, cx| blocks.set_markdown(&node.body, window, cx));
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
            Field::Body => self.body.update(cx, |blocks, cx| blocks.focus(window, cx)),
        }
    }
}
