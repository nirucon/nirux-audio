//! Undo and redo for edits made in the editor (Ctrl+Z, Ctrl+Shift+Z).
//!
//! The kit logs every editor edit (`Shared::user_log`); the history turns
//! them into steps on the editor thread. A drag (begin to end) is one step,
//! and edits that arrive together (a preset or patch chosen, a scene
//! stored over many controls) are one step. Values the instrument changes
//! itself (a morph, a keyswitch, a program change) and host automation are
//! not the editor's and are not undone.
use niruaudio::shared::{Gesture, Shared};

/// Steps kept.
pub const DEPTH: usize = 200;

type Step = Vec<(usize, f32, f32)>;

#[derive(Default)]
pub struct History {
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// A drag in progress, and the edits of the current batch.
    open: Step,
    dragging: usize,
    scratch: Vec<(usize, f32, f32, Gesture)>,
}

impl History {
    /// Read the kit's log into steps (editor thread).
    pub fn pull(&mut self, shared: &Shared) {
        shared
            .user_log_on
            .store(true, std::sync::atomic::Ordering::Relaxed);
        self.scratch.clear();
        shared.take_user_log(&mut self.scratch);
        if self.scratch.is_empty() {
            return;
        }
        let items = std::mem::take(&mut self.scratch);
        for &(id, old, new, g) in &items {
            match g {
                Gesture::Begin => self.dragging += 1,
                Gesture::End => self.dragging = self.dragging.saturating_sub(1),
                _ => {}
            }
            if old != new {
                match self.open.iter_mut().find(|e| e.0 == id) {
                    Some(e) => e.2 = new,
                    None => self.open.push((id, old, new)),
                }
            }
        }
        self.scratch = items;
        if self.dragging == 0 {
            self.close();
        }
    }

    fn close(&mut self) {
        self.open.retain(|e| e.1 != e.2);
        if self.open.is_empty() {
            return;
        }
        self.undo.push(std::mem::take(&mut self.open));
        if self.undo.len() > DEPTH {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Steps back (true when something changed).
    pub fn undo(&mut self, shared: &Shared) -> bool {
        self.pull(shared);
        self.dragging = 0;
        self.close();
        let Some(step) = self.undo.pop() else {
            return false;
        };
        apply(shared, step.iter().rev().map(|e| (e.0, e.1)));
        self.redo.push(step);
        true
    }

    pub fn redo(&mut self, shared: &Shared) -> bool {
        self.pull(shared);
        let Some(step) = self.redo.pop() else {
            return false;
        };
        apply(shared, step.iter().map(|e| (e.0, e.2)));
        self.undo.push(step);
        true
    }

    pub fn len(&self) -> (usize, usize) {
        (self.undo.len(), self.redo.len())
    }
}

/// Set values as editor edits (the host hears them) without logging them.
fn apply(shared: &Shared, values: impl Iterator<Item = (usize, f32)>) {
    use std::sync::atomic::Ordering;
    shared.user_log_on.store(false, Ordering::Relaxed);
    for (id, v) in values {
        shared.edit(id, v, Gesture::Single);
    }
    shared.user_log_on.store(true, Ordering::Relaxed);
}
