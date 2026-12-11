//! Undo and redo for edits made in the editor (Ctrl+Z, Ctrl+Shift+Z).
//!
//! The kit logs every editor edit (`Shared::user_log` for parameters,
//! `Shared::data_edit` for data words: PULSE steps, lengths, resolution,
//! the scene pattern map, stored scenes, MIDI routing, triggers and learn);
//! the history turns them into steps on the editor thread. A drag (begin
//! to end, a knob or a paint stroke over PULSE steps) is one step, and
//! edits that arrive together (a preset or patch chosen, a scene stored
//! over many controls) are one step. Values the instrument changes itself
//! (a morph, a keyswitch, a program change, a patch's data words, a
//! loaded state) and host automation are not the editor's and are not
//! undone.
//!
//! MIDI learn and trigger learn are finished by the audio thread (the
//! next controller or note takes the slot), which cannot log: while a
//! learn waits, the history compares the rig's words (`LEARN_BASE` up to
//! `PULSE_MAP`) with its own copy and makes the change one step.
use crate::damb::scope;
use crate::params::{LEARN_BASE, PULSE_MAP};
use niruaudio::shared::{DataEdit, Gesture, Shared};

/// Steps kept.
pub const DEPTH: usize = 200;

/// The rig's words a learn may change.
const RIG: std::ops::Range<usize> = LEARN_BASE..PULSE_MAP;

#[derive(Clone, Default)]
struct Step {
    /// (parameter, old, new).
    params: Vec<(usize, f32, f32)>,
    /// (data word, old, new).
    data: Vec<(usize, u32, u32)>,
}

impl Step {
    fn is_empty(&self) -> bool {
        self.params.is_empty() && self.data.is_empty()
    }

    fn data(&mut self, i: usize, old: u32, new: u32) {
        match self.data.iter_mut().find(|e| e.0 == i) {
            Some(e) => e.2 = new,
            None => self.data.push((i, old, new)),
        }
    }
}

#[derive(Default)]
pub struct History {
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// A drag in progress, and the edits of the current batch.
    open: Step,
    dragging: usize,
    /// A gesture over data words in progress.
    data_drag: bool,
    scratch: Vec<(usize, f32, f32, Gesture)>,
    data_scratch: Vec<DataEdit>,
    /// The rig's words as the editor last knew them, and whether a learn
    /// was waiting at the last pull.
    rig: Vec<u32>,
    learning: bool,
}

impl History {
    /// Read the kit's log into steps (editor thread).
    pub fn pull(&mut self, shared: &Shared) {
        shared
            .user_log_on
            .store(true, std::sync::atomic::Ordering::Relaxed);
        self.scratch.clear();
        shared.take_user_log(&mut self.scratch);
        let items = std::mem::take(&mut self.scratch);
        for &(id, old, new, g) in &items {
            match g {
                Gesture::Begin => self.dragging += 1,
                Gesture::End => self.dragging = self.dragging.saturating_sub(1),
                _ => {}
            }
            if old != new {
                match self.open.params.iter_mut().find(|e| e.0 == id) {
                    Some(e) => e.2 = new,
                    None => self.open.params.push((id, old, new)),
                }
            }
        }
        self.scratch = items;
        self.data_scratch.clear();
        shared.take_data_log(&mut self.data_scratch);
        let items = std::mem::take(&mut self.data_scratch);
        for e in &items {
            match *e {
                DataEdit::Begin => self.data_drag = true,
                DataEdit::End => self.data_drag = false,
                DataEdit::Set { index, old, new } => {
                    self.open.data(index, old, new);
                    if let Some(w) = index
                        .checked_sub(RIG.start)
                        .and_then(|k| self.rig.get_mut(k))
                    {
                        *w = new;
                    }
                }
            }
        }
        self.data_scratch = items;
        self.watch_learn(shared);
        if self.dragging == 0 && !self.data_drag {
            self.close();
        }
    }

    /// A learn the audio thread finished becomes a step of its own.
    fn watch_learn(&mut self, shared: &Shared) {
        let now =
            shared.scope[scope::LEARN].get() != 0.0 || shared.scope[scope::LEARN_TRIG].get() != 0.0;
        if self.rig.len() == RIG.len() && (self.learning || now) {
            let mut learned = Step::default();
            for (k, w) in self.rig.iter_mut().enumerate() {
                let cur = shared.data_get(RIG.start + k);
                if cur != *w {
                    learned.data(RIG.start + k, *w, cur);
                    *w = cur;
                }
            }
            if !learned.is_empty() {
                // Edits waiting in the open step keep their own step.
                if self.dragging == 0 && !self.data_drag {
                    self.close();
                }
                self.open.data.extend(learned.data);
                self.close();
                shared.mark_dirty();
            }
        } else {
            // No learn: whatever changed the rig (a loaded state) is not
            // the editor's.
            self.rig.clear();
            self.rig.extend(RIG.map(|i| shared.data_get(i)));
        }
        self.learning = now;
    }

    fn close(&mut self) {
        self.open.params.retain(|e| e.1 != e.2);
        self.open.data.retain(|e| e.1 != e.2);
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
        self.data_drag = false;
        self.close();
        let Some(step) = self.undo.pop() else {
            return false;
        };
        self.apply(
            shared,
            step.params.iter().rev().map(|e| (e.0, e.1)),
            step.data.iter().rev().map(|e| (e.0, e.1)),
        );
        self.redo.push(step);
        true
    }

    pub fn redo(&mut self, shared: &Shared) -> bool {
        self.pull(shared);
        let Some(step) = self.redo.pop() else {
            return false;
        };
        self.apply(
            shared,
            step.params.iter().map(|e| (e.0, e.2)),
            step.data.iter().map(|e| (e.0, e.2)),
        );
        self.undo.push(step);
        true
    }

    pub fn len(&self) -> (usize, usize) {
        (self.undo.len(), self.redo.len())
    }

    /// Set values and words as editor edits (the host hears them and the
    /// project is marked changed) without logging them.
    fn apply(
        &mut self,
        shared: &Shared,
        values: impl Iterator<Item = (usize, f32)>,
        words: impl Iterator<Item = (usize, u32)>,
    ) {
        use std::sync::atomic::Ordering;
        shared.user_log_on.store(false, Ordering::Relaxed);
        for (id, v) in values {
            shared.edit(id, v, Gesture::Single);
        }
        for (i, w) in words {
            shared.data_edit(i, w);
            if let Some(r) = i.checked_sub(RIG.start).and_then(|k| self.rig.get_mut(k)) {
                *r = w;
            }
        }
        shared.user_log_on.store(true, Ordering::Relaxed);
    }
}
