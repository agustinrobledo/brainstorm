use brain_core::{BoardId, NodeId, Snapshot};

const LIMIT: usize = 200;

pub struct Step {
    pub before: Snapshot,
    pub after: Snapshot,
    pub board: BoardId,
    pub typing: Option<(NodeId, u64)>,
}

#[derive(Default)]
pub struct History {
    undo: Vec<Step>,
    redo: Vec<Step>,
}

impl History {
    pub fn push(&mut self, step: Step) {
        self.redo.clear();
        if let Some(typing) = &step.typing
            && let Some(last) = self.undo.last_mut()
            && last.typing.as_ref() == Some(typing)
        {
            last.after = step.after;
            return;
        }
        self.undo.push(step);
        if self.undo.len() > LIMIT {
            self.undo.remove(0);
        }
    }

    /// The step an undo would take back.
    pub fn last(&self) -> Option<&Step> {
        self.undo.last()
    }

    pub fn undo(&mut self) -> Option<&Step> {
        let step = self.undo.pop()?;
        self.redo.push(step);
        self.redo.last()
    }

    pub fn redo(&mut self) -> Option<&Step> {
        let step = self.redo.pop()?;
        self.undo.push(step);
        self.undo.last()
    }

    pub fn forget_if_new(&mut self, id: &NodeId) -> bool {
        let mut created = false;
        while let Some(last) = self.undo.last()
            && last.before.ids() == std::slice::from_ref(id)
        {
            created |= !last.before.has(id);
            self.undo.pop();
        }
        created
    }

}
