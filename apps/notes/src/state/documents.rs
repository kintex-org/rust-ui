//! Opening, editing, saving and closing notes.

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use rui::primitives::toast::ToastData;
use rui::traits::TextSelection;

use super::document::{Document, Load, SaveState, lock, write};
use super::{AppState, Dialog, Mode, Reply, set_changed, tasks};
use crate::vault::ops;
use crate::vault::text::{find_folded, fold};
use crate::vault::{FsError, NotePath, SaveError};

/// Pause in typing after which a note is written.
const AUTOSAVE_AFTER: Duration = Duration::from_millis(700);
/// Pause in typing after which the preview follows.
const SETTLE_AFTER: Duration = Duration::from_millis(250);
/// Notes remembered for quick open.
const RECENT: usize = 20;
/// How long and how often to wait for an editor before focusing it.
const FOCUS_RETRY: Duration = Duration::from_millis(10);
const FOCUS_TRIES: u32 = 20;

impl AppState {
    pub(crate) fn document(&self, id: u64) -> Option<Rc<Document>> {
        self.0.documents.with_untracked(|documents| {
            documents.iter().find(|document| document.id == id).cloned()
        })
    }

    pub(crate) fn active_document(&self) -> Option<Rc<Document>> {
        self.0
            .active
            .get_untracked()
            .and_then(|id| self.document(id))
    }

    /// Shows the note at `path` in its tab, reading it first if needed.
    pub(crate) fn open_note(&self, path: &NotePath) {
        let open = self.0.documents.with_untracked(|documents| {
            documents
                .iter()
                .find(|document| document.path.get_untracked() == *path)
                .map(|document| document.id)
        });
        if let Some(id) = open {
            self.activate(id);
            return;
        }
        let Some(fs) = self.fs() else {
            return;
        };
        let id = self.0.next_document.get() + 1;
        self.0.next_document.set(id);
        let owner = self.0.owner.child();
        let document = Document::new(id, owner, path.clone());
        self.0
            .documents
            .update(|documents| documents.push(document));
        self.activate(id);
        let folder = self.0.folder_generation.get();
        let path = path.clone();
        self.background(move || Reply::Loaded {
            folder,
            doc: id,
            result: fs.read(&path),
        });
    }

    pub(super) fn loaded(&self, folder: u64, id: u64, result: Result<Vec<u8>, FsError>) {
        if folder != self.0.folder_generation.get() {
            return;
        }
        let Some(document) = self.document(id) else {
            return;
        };
        if document.load.get_untracked() != Load::Loading {
            return;
        }
        match result {
            Ok(bytes) => {
                document.adopt(bytes);
                if self.0.active.get_untracked() == Some(id) {
                    self.focus_editor(&document);
                }
            }
            Err(error) => document.load.set(Load::Failed(error.to_string())),
        }
    }

    /// Makes an open note the visible one.
    pub(crate) fn activate(&self, id: u64) {
        let Some(document) = self.document(id) else {
            return;
        };
        if let Some(previous) = self.active_document()
            && previous.id != id
        {
            self.save_in_background(&previous);
        }
        set_changed(self.0.active, Some(id));
        let path = document.path.get_untracked();
        self.reveal(&path);
        let mut recent = self.0.recent.borrow_mut();
        recent.retain(|seen| *seen != path);
        recent.insert(0, path);
        recent.truncate(RECENT);
        drop(recent);
        if document.load.get_untracked() == Load::Ready {
            self.focus_editor(&document);
        }
    }

    /// Puts the caret into the editor once it is on screen, at the match of a
    /// search when the note was opened from one.
    fn focus_editor(&self, document: &Rc<Document>) {
        let jump = self
            .0
            .jump
            .borrow_mut()
            .take()
            .filter(|(id, ..)| *id == document.id)
            .map(|(_, line, word)| (line, word));
        if self.0.mode.get_untracked() != Mode::Preview {
            self.focus_when_mounted(Rc::clone(document), jump, FOCUS_TRIES);
        }
    }

    /// The field of a note that just loaded is built a moment later, so this
    /// tries again for a short while.
    fn focus_when_mounted(
        &self,
        document: Rc<Document>,
        jump: Option<(usize, String)>,
        tries: u32,
    ) {
        let state = self.clone();
        self.later(FOCUS_RETRY, move || {
            // The tab may have changed again in between.
            if state.0.active.get_untracked() != Some(document.id)
                || state.0.palette.get_untracked().is_some()
                || state.0.dialog.get_untracked().is_some()
            {
                return;
            }
            let editor = document.editor.borrow().clone();
            if !editor.is_bound() {
                if tries > 0 {
                    state.focus_when_mounted(document, jump, tries - 1);
                }
                return;
            }
            editor.focus();
            if let Some((line, word)) = jump {
                let (start, end) = document
                    .text
                    .with_untracked(|text| position(text, line, &word));
                editor.set_selection(TextSelection::new(start, end));
            }
        });
    }

    /// Opens a search result and selects the match.
    pub(crate) fn open_match(&self, path: &NotePath, line: usize, word: &str) {
        let open = self.0.documents.with_untracked(|documents| {
            documents
                .iter()
                .find(|document| document.path.get_untracked() == *path)
                .map(|document| document.id)
        });
        let id = open.unwrap_or(self.0.next_document.get() + 1);
        if line > 0 {
            *self.0.jump.borrow_mut() = Some((id, line, word.to_string()));
            if self.0.mode.get_untracked() == Mode::Preview {
                self.0.mode.set(Mode::Editor);
            }
        }
        self.open_note(path);
    }

    /// Takes over what was typed.
    pub(crate) fn edit(&self, document: &Rc<Document>, text: String) {
        if !document.editable() || document.text.with_untracked(|old| *old == text) {
            return;
        }
        document.revision.set(document.revision.get() + 1);
        document.text.set(text);
        if !matches!(
            document.state.get_untracked(),
            SaveState::Conflict | SaveState::Deleted
        ) {
            set_changed(document.state, SaveState::Unsaved);
            self.schedule_autosave(document);
        }
        self.cancel(document.settle.take());
        let settled = Rc::clone(document);
        document.settle.set(self.later(SETTLE_AFTER, move || {
            settled.settle.set(None);
            set_changed(settled.settled, settled.text.get_untracked());
        }));
    }

    fn schedule_autosave(&self, document: &Rc<Document>) {
        self.cancel(document.autosave.take());
        let state = self.clone();
        let target = Rc::clone(document);
        document.autosave.set(self.later(AUTOSAVE_AFTER, move || {
            target.autosave.set(None);
            state.save_in_background(&target);
        }));
    }

    /// Ticks or clears the task number `index` of the active note.
    pub(crate) fn toggle_task(&self, document: &Rc<Document>, index: usize, checked: bool) {
        let updated = document
            .text
            .with_untracked(|text| tasks::set_task(text, index, checked));
        if let Some(updated) = updated {
            self.edit(document, updated.clone());
            // A click shows at once.
            set_changed(document.settled, updated);
        }
    }

    /// Writes a note's edits with a worker.
    pub(crate) fn save_in_background(&self, document: &Rc<Document>) {
        self.cancel(document.autosave.take());
        let state = document.state.get_untracked();
        if !document.editable()
            || matches!(state, SaveState::Conflict | SaveState::Deleted)
            || !document.dirty()
        {
            return;
        }
        let Some(fs) = self.fs() else {
            return;
        };
        document.state.set(SaveState::Saving);
        let folder = self.0.folder_generation.get();
        let id = document.id;
        let revision = document.revision.get();
        let path = document.path.get_untracked();
        let text = document.text.get_untracked();
        let format = document.format.get();
        let disk = Arc::clone(&document.disk);
        self.background(move || Reply::Saved {
            folder,
            doc: id,
            revision,
            result: write(&disk, fs.as_ref(), &path, &text, format, revision),
        });
    }

    /// Writes a note's edits before returning. `false` when they are still only
    /// in memory.
    pub(crate) fn flush(&self, document: &Rc<Document>) -> bool {
        self.cancel(document.autosave.take());
        if !document.editable() || !document.dirty() {
            return true;
        }
        if matches!(
            document.state.get_untracked(),
            SaveState::Conflict | SaveState::Deleted
        ) {
            return false;
        }
        let Some(fs) = self.fs() else {
            return false;
        };
        let revision = document.revision.get();
        let path = document.path.get_untracked();
        let result = document.text.with_untracked(|text| {
            write(
                &document.disk,
                fs.as_ref(),
                &path,
                text,
                document.format.get(),
                revision,
            )
        });
        let written = result.is_ok();
        self.saved(document, revision, result);
        written
    }

    /// Writes all edits. On failure the first note concerned is shown.
    pub(crate) fn flush_all(&self) -> bool {
        let failed: Vec<_> = self
            .0
            .documents
            .get_untracked()
            .into_iter()
            .filter(|document| !self.flush(document))
            .collect();
        let Some(first) = failed.first() else {
            return true;
        };
        self.activate(first.id);
        if first.state.get_untracked() == SaveState::Conflict {
            self.0.dialog.set(Some(Dialog::Conflict { doc: first.id }));
        }
        false
    }

    /// Starts saving every note, for example when the window loses focus.
    pub(crate) fn save_all_in_background(&self) {
        for document in self.0.documents.get_untracked() {
            self.save_in_background(&document);
        }
    }

    /// Applies the outcome of a save.
    pub(super) fn saved(
        &self,
        document: &Rc<Document>,
        revision: u64,
        result: Result<(), SaveError>,
    ) {
        let (written, bytes) = {
            let disk = lock(&document.disk);
            (disk.written, disk.bytes.clone())
        };
        match result {
            Ok(()) => {
                let path = document.path.get_untracked();
                self.index_note(&path, &bytes);
                let state = document.state.get_untracked();
                if !matches!(state, SaveState::Conflict | SaveState::Deleted) {
                    let next = if written >= document.revision.get() {
                        SaveState::Saved
                    } else {
                        SaveState::Unsaved
                    };
                    set_changed(document.state, next);
                }
            }
            // A later save already covered this revision.
            Err(_) if written >= revision => {}
            Err(SaveError::Changed(Some(_))) => self.conflict(document),
            Err(SaveError::Changed(None)) => set_changed(document.state, SaveState::Deleted),
            Err(SaveError::Failed(error)) => {
                let name = document.path.get_untracked().stem().to_string();
                if !matches!(document.state.get_untracked(), SaveState::Failed(_)) {
                    self.toast(
                        ToastData::error(format!("Could not save {name}"))
                            .description(error.to_string()),
                    );
                }
                set_changed(document.state, SaveState::Failed(error.to_string()));
            }
        }
    }

    fn conflict(&self, document: &Rc<Document>) {
        self.cancel(document.autosave.take());
        set_changed(document.state, SaveState::Conflict);
        if self.0.dialog.get_untracked().is_none() {
            self.0.palette.set(None);
            self.0
                .dialog
                .set(Some(Dialog::Conflict { doc: document.id }));
        }
    }

    /// Saves the active note now, or asks what to do when it cannot be.
    pub(crate) fn save_now(&self) {
        let Some(document) = self.active_document() else {
            return;
        };
        match document.state.get_untracked() {
            SaveState::Conflict => self
                .0
                .dialog
                .set(Some(Dialog::Conflict { doc: document.id })),
            SaveState::Deleted => self.restore(document.id),
            _ => {
                self.flush(&document);
            }
        }
    }

    /// Compares a note with its file after other programs had a chance to
    /// change it.
    pub(super) fn reconcile(&self, document: &Rc<Document>) {
        if document.load.get_untracked() != Load::Ready {
            return;
        }
        let Some(fs) = self.fs() else {
            return;
        };
        let path = document.path.get_untracked();
        // Read under the lock, so a running save cannot slip in between.
        let (current, same, dirty) = {
            let disk = lock(&document.disk);
            let current = fs.read(&path);
            let same = current.as_ref().ok() == Some(&disk.bytes);
            (current, same, document.revision.get() > disk.written)
        };
        let name = path.stem().to_string();
        match current {
            Ok(_) if same => {
                if document.state.get_untracked() == SaveState::Deleted {
                    let next = if dirty {
                        SaveState::Unsaved
                    } else {
                        SaveState::Saved
                    };
                    document.state.set(next);
                    self.save_in_background(document);
                }
            }
            Ok(bytes) => {
                if !dirty {
                    document.adopt(bytes);
                    self.toast(ToastData::info(format!(
                        "Reloaded {name}, it changed on disk"
                    )));
                } else if bytes == document.encoded() {
                    document.adopt(bytes);
                } else {
                    self.conflict(document);
                }
            }
            Err(FsError::NotFound) => {
                self.cancel(document.autosave.take());
                set_changed(document.state, SaveState::Deleted);
            }
            Err(error) => set_changed(document.state, SaveState::Failed(error.to_string())),
        }
    }

    /// Conflict answer: the text of the app replaces the file.
    pub(crate) fn keep_mine(&self, id: u64) {
        self.0.dialog.set(None);
        let (Some(document), Some(fs)) = (self.document(id), self.fs()) else {
            return;
        };
        let path = document.path.get_untracked();
        match fs.read(&path) {
            Ok(theirs) => {
                lock(&document.disk).bytes = theirs;
                document.state.set(SaveState::Unsaved);
                // The file must change even when nothing was typed since.
                document.revision.set(document.revision.get() + 1);
                self.flush(&document);
            }
            Err(FsError::NotFound) => self.restore(id),
            Err(error) => self
                .toast(ToastData::error("Could not read the file").description(error.to_string())),
        }
        self.next_conflict();
    }

    /// Conflict answer: the file replaces the text of the app.
    pub(crate) fn load_theirs(&self, id: u64) {
        self.0.dialog.set(None);
        let (Some(document), Some(fs)) = (self.document(id), self.fs()) else {
            return;
        };
        match fs.read(&document.path.get_untracked()) {
            Ok(bytes) => {
                document.adopt(bytes.clone());
                self.index_note(&document.path.get_untracked(), &bytes);
            }
            Err(FsError::NotFound) => {
                document.state.set(SaveState::Deleted);
            }
            Err(error) => self
                .toast(ToastData::error("Could not read the file").description(error.to_string())),
        }
        self.next_conflict();
    }

    /// Conflict answer: the text of the app goes into a new note next to the
    /// file, and the tab shows the file.
    pub(crate) fn save_copy(&self, id: u64) {
        let (Some(document), Some(fs)) = (self.document(id), self.fs()) else {
            self.0.dialog.set(None);
            return;
        };
        let path = document.path.get_untracked();
        let name = format!("{} (my version).md", path.stem());
        match ops::create_free(fs.as_ref(), &path.parent(), &name, &document.encoded()) {
            Ok(copy) => {
                let bytes = document.encoded();
                self.index_note(&copy, &bytes);
                self.toast(ToastData::success(format!(
                    "Your version is saved as {}",
                    copy.stem()
                )));
                self.load_theirs(id);
            }
            Err(error) => {
                self.toast(ToastData::error("Could not save a copy").description(error.to_string()))
            }
        }
    }

    /// Shows the dialog of another note that still waits for an answer.
    fn next_conflict(&self) {
        let waiting = self.0.documents.with_untracked(|documents| {
            documents
                .iter()
                .find(|document| document.state.get_untracked() == SaveState::Conflict)
                .map(|document| document.id)
        });
        if let Some(id) = waiting {
            self.activate(id);
            self.0.dialog.set(Some(Dialog::Conflict { doc: id }));
        }
    }

    /// Writes a deleted note again.
    pub(crate) fn restore(&self, id: u64) {
        self.0.dialog.set(None);
        let (Some(document), Some(fs)) = (self.document(id), self.fs()) else {
            return;
        };
        let path = document.path.get_untracked();
        let data = document.encoded();
        match fs.create_new(&path, &data) {
            Ok(()) => {
                {
                    let mut disk = lock(&document.disk);
                    disk.bytes = data.clone();
                    disk.written = document.revision.get();
                }
                document.state.set(SaveState::Saved);
                self.index_note(&path, &data);
                self.rescan();
            }
            Err(FsError::Exists) => self.reconcile(&document),
            Err(error) => self
                .toast(ToastData::error("Could not save the note").description(error.to_string())),
        }
    }

    /// Closes a tab after writing its edits. Asks first when that fails.
    pub(crate) fn close(&self, id: u64) {
        let Some(document) = self.document(id) else {
            return;
        };
        if !self.flush(&document) {
            self.activate(id);
            match document.state.get_untracked() {
                SaveState::Conflict => self.0.dialog.set(Some(Dialog::Conflict { doc: id })),
                SaveState::Deleted => self.0.dialog.set(Some(Dialog::Deleted { doc: id })),
                _ => {}
            }
            return;
        }
        self.drop_document(id);
    }

    /// Removes a tab, discarding whatever was not written.
    pub(crate) fn drop_document(&self, id: u64) {
        let documents = self.0.documents.get_untracked();
        let Some(position) = documents.iter().position(|document| document.id == id) else {
            return;
        };
        let document = Rc::clone(&documents[position]);
        self.cancel(document.autosave.take());
        self.cancel(document.settle.take());
        if self.0.active.get_untracked() == Some(id) {
            let next = documents
                .get(position + 1)
                .or_else(|| position.checked_sub(1).and_then(|at| documents.get(at)))
                .map(|document| document.id);
            self.0.active.set(None);
            if let Some(next) = next {
                self.activate(next);
            }
        }
        self.0
            .documents
            .update(|documents| documents.retain(|document| document.id != id));
        // The views of the tab unmount first.
        self.later(Duration::from_millis(1), move || document.owner.dispose());
    }

    /// Activates the tab `step` places further.
    pub(crate) fn cycle(&self, step: isize) {
        let documents = self.0.documents.get_untracked();
        let Some(active) = self.0.active.get_untracked() else {
            return;
        };
        let Some(position) = documents.iter().position(|document| document.id == active) else {
            return;
        };
        let count = documents.len() as isize;
        let next = (position as isize + step).rem_euclid(count) as usize;
        self.activate(documents[next].id);
    }

    /// Follows the window: rescan when it gets focus, save when it loses it.
    pub(crate) fn window_focus_changed(&self, focused: bool) {
        if focused {
            self.rescan();
        } else {
            self.save_all_in_background();
        }
    }
}

/// Byte range to select for a match of `word` in line `line` (from 1), or the
/// start of that line.
fn position(text: &str, line: usize, word: &str) -> (usize, usize) {
    let mut start = 0;
    for (number, content) in text.split('\n').enumerate() {
        if number + 1 == line {
            return match find_folded(content, &fold(word)) {
                Some(range) => (start + range.start, start + range.end),
                None => (start, start),
            };
        }
        start += content.len() + 1;
    }
    (text.len(), text.len())
}

#[cfg(test)]
mod position_tests {
    use super::*;

    #[test]
    fn a_match_is_found_by_line_and_bytes() {
        let text = "eins\nÜber den Wolken\n";
        assert_eq!(position(text, 2, "wolken"), (15, 21));
        assert_eq!(&text[15..21], "Wolken");
        assert_eq!(position(text, 1, "fehlt"), (0, 0));
        assert_eq!(position(text, 9, "x"), (text.len(), text.len()));
    }
}
