//! The object document's own keys, while it is the window's: Ctrl+Z and Ctrl+Y or Ctrl+Shift+Z undo and redo its own history (never the
//! project's), Delete deletes what is selected, Escape gives up what is in hand (`object_escape`), then lets the selection go. A plain letter
//! is a shortcut's (`scene.rs`: HH, HC, HI, IC, HR and ZF are slice 3's, RP, CM, ME, MV, CO, RO, RE, OF, MM and DM slice 6's, AL and DI slice
//! 7's). With a question or a dialog open the keys are its: Escape says no, and a letter is never a shortcut's. Ctrl+S needs the window's
//! file dialog, so it is `ui/object/window.rs`'s.

use rune::{Key, KeyEvent};

use crate::app::App;

impl App {
    pub fn object_undo(&mut self) -> bool {
        // While a form is sketched, Undo is the sketch's own (slice 8).
        if self.object_sketching() {
            return self.object_sketch_undo();
        }
        self.objects.active_doc_mut().is_some_and(|d| d.undo())
    }

    pub fn object_redo(&mut self) -> bool {
        // The sketch has no Redo: the document's would bring back a step under the open sketch (its form's place would move).
        if self.object_sketching() {
            return false;
        }
        self.objects.active_doc_mut().is_some_and(|d| d.redo())
    }

    /// Delete: the selected forms and symbols of the document shown go, as one step.
    pub fn object_delete(&mut self) -> bool {
        if self.object_sketching() {
            return self.object_sketch_delete();
        }
        let Some(doc) = self.objects.active_doc_mut() else { return false };
        match doc.delete_selection() {
            Ok(done) => done,
            Err(why) => {
                self.message = Some(why);
                false
            }
        }
    }

    /// Escape: the letters of a shortcut that wait (slice 3) are dropped first, so a tool in hand is never put down under a half-typed code;
    /// else a sketch's shape and tool (slice 8), a handle held, a dimension tool in hand and Align's padlock (slice 7), a drag or the tool
    /// in hand (slice 6), in that order; else what is selected is let go. False when nothing was.
    pub fn object_escape(&mut self) -> bool {
        if self.drop_typed() {
            return true;
        }
        // While a form is sketched, Escape is the sketch's: its shape's points, then its tool (slice 8).
        if self.object_sketching() {
            return self.object_sketch_escape();
        }
        // A handle held, a dimension tool in hand and Align's padlock go first (slice 7), then a drag or the tool in hand (slice 6).
        if self.object_cancel_drag() || self.object_tools_escape() {
            return true;
        }
        match self.objects.active_doc_mut() {
            Some(doc) if !doc.selection.is_empty() => {
                doc.selection.clear();
                true
            }
            _ => false,
        }
    }

    /// A key while an object document is the window's: true when it was taken.
    pub fn object_key(&mut self, key: &KeyEvent) -> bool {
        if self.objects.asking.is_some() || self.objects.closing.is_some() {
            if matches!(key.key, Key::Escape) {
                self.objects.asking = None;
                self.objects.closing = None;
            }
            return true;
        }
        // A project dialog opened from Manage is over the window: Escape closes it.
        if self.dialogs.any() {
            if matches!(key.key, Key::Escape) {
                self.close_dialogs();
                return true;
            }
            return false;
        }
        // With a dialog open the keys are its: Escape says no, the rest goes on to the box that has the focus.
        if self.object_dialog_open() {
            if matches!(key.key, Key::Escape) {
                self.object_dialog_close();
                return true;
            }
            return false;
        }
        // Associate Object Parameter (a row's "=") is open: Escape says no, the rest goes on to the box that has the focus.
        if self.object_assoc_active() {
            if matches!(key.key, Key::Escape) {
                self.object_assoc_cancel();
                return true;
            }
            return false;
        }
        // Slice 7's two dialogs (Create Parameter, "Constraints are not satisfied") are over the window as well: Escape closes them, and a
        // letter is the box's, never a shortcut's.
        if self.objects.active_doc().is_some_and(|d| d.dims.creating.is_some() || d.dims.unsatisfied.is_some()) {
            if matches!(key.key, Key::Escape) {
                self.object_create_cancel();
                self.object_answer_unsatisfied(false);
                return true;
            }
            return false;
        }
        // The modelling view of an adaptive object ends a chain, puts a tool down and deletes what it has selected (slice 9). A sketch is
        // never open there (an adaptive object has no forms to sketch), so slice 8's early returns in Undo, Redo, Delete and Escape
        // come to the same.
        if self.adaptive_key(key) {
            return true;
        }
        match (&key.key, key.mods.cmd, key.mods.shift) {
            (Key::Command('z'), true, false) => {
                self.object_undo();
            }
            (Key::Command('z'), true, true) | (Key::Command('y'), true, _) => {
                self.object_redo();
            }
            (Key::Delete, false, _) => {
                self.object_delete();
            }
            (Key::Escape, false, _) => return self.object_escape(),
            // A letter or digit typed plainly, with no key held but Shift, is a shortcut's (HH, HC, HI, IC, HR, ZF).
            (Key::Text(text), false, _) if !key.mods.alt && !key.mods.ctrl && !key.mods.logo => {
                return match (text.chars().next(), text.chars().count()) {
                    (Some(c), 1) => self.object_type(c),
                    _ => false,
                };
            }
            _ => return false,
        }
        true
    }
}
