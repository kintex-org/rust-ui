//! The file tree and everything that changes it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

use rui::primitives::toast::ToastData;

use super::{AppState, Dialog, Palette, Reply, set_changed};
use crate::vault::index::Index;
use crate::vault::ops::{self, Imported};
use crate::vault::text::fold;
use crate::vault::{EntryKind, NotePath};

/// One visible line of the file tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Row {
    pub path: NotePath,
    /// Folders above, 0 for the top level.
    pub depth: usize,
    pub folder: bool,
    pub open: bool,
}

/// The lines of the tree: folders before notes, each sorted by name, with the
/// content of the expanded folders.
pub(crate) fn rows(index: &Index, expanded: &BTreeSet<NotePath>) -> Vec<Row> {
    // Children per folder: folders first, then by the shown title without case.
    let mut children: BTreeMap<NotePath, Vec<(bool, String, NotePath)>> = BTreeMap::new();
    let entries = index
        .folders
        .iter()
        .map(|path| (path, true))
        .chain(index.notes.keys().map(|path| (path, false)));
    for (path, folder) in entries {
        children
            .entry(path.parent())
            .or_default()
            .push((!folder, fold(path.stem()), path.clone()));
    }
    for list in children.values_mut() {
        list.sort();
    }
    fn walk(
        folder: &NotePath,
        depth: usize,
        children: &BTreeMap<NotePath, Vec<(bool, String, NotePath)>>,
        expanded: &BTreeSet<NotePath>,
        rows: &mut Vec<Row>,
    ) {
        for (note, _, path) in children.get(folder).into_iter().flatten() {
            let folder = !note;
            let open = folder && expanded.contains(path);
            rows.push(Row {
                path: path.clone(),
                depth,
                folder,
                open,
            });
            if open {
                walk(path, depth + 1, children, expanded, rows);
            }
        }
    }
    let mut rows = Vec::new();
    walk(&NotePath::root(), 0, &children, expanded, &mut rows);
    rows
}

impl AppState {
    /// Opens or closes a folder of the tree.
    pub(crate) fn set_expanded(&self, folder: &NotePath, open: bool) {
        if self.0.expanded.with_untracked(|set| set.contains(folder)) != open {
            self.0.expanded.update(|set| {
                if open {
                    set.insert(folder.clone());
                } else {
                    set.remove(folder);
                }
            });
        }
    }

    /// Selects a path in the tree and expands the folders above it.
    pub(crate) fn reveal(&self, path: &NotePath) {
        let mut folder = path.parent();
        while !folder.is_root() {
            self.set_expanded(&folder, true);
            folder = folder.parent();
        }
        set_changed(self.0.selected, Some(path.clone()));
    }

    pub(crate) fn select(&self, path: &NotePath) {
        set_changed(self.0.selected, Some(path.clone()));
    }

    fn is_folder(&self, path: &NotePath) -> bool {
        self.0
            .index
            .with_untracked(|index| index.folders.contains(path))
    }

    /// Where new and dropped notes go: the selected folder, or the folder of
    /// the selected note.
    pub(crate) fn target_folder(&self) -> NotePath {
        match self.0.selected.get_untracked() {
            Some(path) if self.is_folder(&path) => path,
            Some(path) => path.parent(),
            None => NotePath::root(),
        }
    }

    /// The path an action applies to when none is named.
    fn subject(&self, path: Option<NotePath>) -> Option<NotePath> {
        path.or_else(|| self.0.selected.get_untracked())
            .or_else(|| {
                self.active_document()
                    .map(|document| document.path.get_untracked())
            })
    }

    fn ask(&self, dialog: Dialog, input: &str) {
        if self.0.folder.get_untracked().is_none() {
            return;
        }
        self.0.palette.set(None);
        self.0.input.set(input.to_string());
        self.0.input_error.set(None);
        self.0.dialog.set(Some(dialog));
    }

    pub(crate) fn ask_new_note(&self) {
        let folder = self.target_folder();
        self.ask(Dialog::NewNote { folder }, "");
    }

    pub(crate) fn ask_new_folder(&self) {
        let folder = self.target_folder();
        self.ask(Dialog::NewFolder { folder }, "");
    }

    pub(crate) fn ask_rename(&self, path: Option<NotePath>) {
        let Some(path) = self.subject(path) else {
            return;
        };
        let name = if self.is_folder(&path) {
            path.name()
        } else {
            path.stem()
        }
        .to_string();
        self.ask(Dialog::Rename { path }, &name);
    }

    pub(crate) fn ask_move(&self, path: Option<NotePath>) {
        let Some(path) = self.subject(path) else {
            return;
        };
        self.show_palette(Palette::Move { path });
    }

    pub(crate) fn ask_trash(&self, path: Option<NotePath>) {
        let Some(path) = self.subject(path) else {
            return;
        };
        self.ask(Dialog::ConfirmTrash { path }, "");
    }

    pub(crate) fn close_dialog(&self) {
        self.0.dialog.set(None);
    }

    /// Carries out the open dialog. It stays open with a message when the name
    /// cannot be used.
    pub(crate) fn submit_dialog(&self) {
        let Some(dialog) = self.0.dialog.get_untracked() else {
            return;
        };
        let input = self.0.input.get_untracked();
        let result = match &dialog {
            Dialog::NewNote { folder } => self.create_note(folder, &input),
            Dialog::NewFolder { folder } => self.create_folder(folder, &input),
            Dialog::Rename { path } => self.rename(path, &input),
            Dialog::ConfirmTrash { path } => self.trash(path),
            _ => return,
        };
        match result {
            Ok(()) => self.0.dialog.set(None),
            Err(message) => self.0.input_error.set(Some(message)),
        }
    }

    pub(crate) fn create_note(&self, folder: &NotePath, name: &str) -> Result<(), String> {
        let fs = self.fs().ok_or("No folder is open.")?;
        let path =
            ops::create_note(fs.as_ref(), folder, name, b"").map_err(|error| error.to_string())?;
        self.index_note(&path, b"");
        self.0.dialog.set(None);
        if self.0.mode.get_untracked() == super::Mode::Preview {
            self.0.mode.set(super::Mode::Editor);
        }
        self.open_note(&path);
        Ok(())
    }

    fn create_folder(&self, folder: &NotePath, name: &str) -> Result<(), String> {
        let fs = self.fs().ok_or("No folder is open.")?;
        let path =
            ops::create_folder(fs.as_ref(), folder, name).map_err(|error| error.to_string())?;
        let index = self.0.index.get_untracked().with_folder(&path);
        self.0.index.set(Arc::new(index));
        self.reveal(&path);
        self.rescan();
        Ok(())
    }

    /// Writes the edits of the open notes at or below `path`, before it is
    /// moved.
    fn flush_within(&self, path: &NotePath) -> Result<(), String> {
        for document in self.0.documents.get_untracked() {
            if document.path.get_untracked().is_within(path) && !self.flush(&document) {
                return Err(format!(
                    "{} has edits that are not saved. Resolve that first.",
                    document.path.get_untracked().stem()
                ));
            }
        }
        Ok(())
    }

    /// Follows a rename in the open notes and the tree.
    fn moved(&self, from: &NotePath, to: &NotePath) {
        for document in self.0.documents.get_untracked() {
            let path = document.path.get_untracked();
            if path.is_within(from) {
                document.path.set(path.moved(from, to));
            }
        }
        let expanded: BTreeSet<NotePath> = self.0.expanded.with_untracked(|set| {
            set.iter()
                .map(|path| {
                    if path.is_within(from) {
                        path.moved(from, to)
                    } else {
                        path.clone()
                    }
                })
                .collect()
        });
        set_changed(self.0.expanded, expanded);
        for seen in self.0.recent.borrow_mut().iter_mut() {
            if seen.is_within(from) {
                *seen = seen.moved(from, to);
            }
        }
        // Keep the tree right until the scan is back.
        let index = self.0.index.get_untracked().moved(from, to);
        self.0.index.set(Arc::new(index));
        self.reveal(to);
        self.rescan();
    }

    fn rename(&self, path: &NotePath, name: &str) -> Result<(), String> {
        let fs = self.fs().ok_or("No folder is open.")?;
        self.flush_within(path)?;
        let target = ops::rename(fs.as_ref(), path, name).map_err(|error| error.to_string())?;
        if target != *path {
            self.moved(path, &target);
        }
        Ok(())
    }

    /// Moves a note or folder into `folder`.
    pub(crate) fn move_to(&self, path: &NotePath, folder: &NotePath) {
        self.0.palette.set(None);
        let Some(fs) = self.fs() else {
            return;
        };
        let result = self.flush_within(path).and_then(|()| {
            ops::move_to(fs.as_ref(), path, folder).map_err(|error| error.to_string())
        });
        match result {
            Ok(target) if target != *path => self.moved(path, &target),
            Ok(_) => {}
            Err(message) => self.toast(
                ToastData::error(format!("Could not move {}", path.name())).description(message),
            ),
        }
    }

    fn trash(&self, path: &NotePath) -> Result<(), String> {
        let fs = self.fs().ok_or("No folder is open.")?;
        self.flush_within(path)?;
        let name = if fs.kind(path) == Some(EntryKind::Folder) {
            path.name()
        } else {
            path.stem()
        };
        ops::trash(fs.as_ref(), path).map_err(|error| error.to_string())?;
        self.toast(ToastData::success(format!("Moved {name} to .trash")));
        for document in self.0.documents.get_untracked() {
            if document.path.get_untracked().is_within(path) {
                self.drop_document(document.id);
            }
        }
        self.0
            .recent
            .borrow_mut()
            .retain(|seen| !seen.is_within(path));
        let index = self.0.index.get_untracked().without(path);
        self.0.index.set(Arc::new(index));
        set_changed(self.0.selected, None);
        self.rescan();
        Ok(())
    }

    /// Copies dropped files into the folder. A dropped folder is opened when no
    /// folder is open yet.
    pub(crate) fn import(&self, paths: Vec<PathBuf>) {
        let Some(fs) = self.fs() else {
            match paths.iter().find(|path| path.is_dir()) {
                Some(folder) => {
                    self.open_folder(folder);
                }
                None => self.toast(ToastData::info("Open a folder before adding files")),
            }
            return;
        };
        let target = self.target_folder();
        let folder = self.0.folder_generation.get();
        self.background(move || Reply::Imported {
            folder,
            imported: ops::import(fs.as_ref(), &paths, &target),
        });
    }

    pub(super) fn imported(&self, imported: Imported) {
        match imported.notes.as_slice() {
            [] => {}
            [one] => {
                self.toast(ToastData::success(format!("Added {}", one.stem())));
            }
            many => self.toast(ToastData::success(format!("Added {} notes", many.len()))),
        }
        if let Some((name, reason)) = imported.skipped.first() {
            let title = match imported.skipped.len() {
                1 => format!("{name} was not added"),
                count => format!("{count} files were not added"),
            };
            self.toast(ToastData::warning(title).description(reason.clone()));
        }
        if let Some(last) = imported.notes.last() {
            self.rescan();
            self.open_note(last);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MemoryFs;

    #[test]
    fn notes_sort_by_title_not_by_file_name() {
        let fs = MemoryFs::new("Notes");
        fs.write("Plan (copy).md", "");
        fs.write("Plan.md", "");
        let index = Index::scan(&fs, &Index::default()).unwrap();
        let shown: Vec<_> = rows(&index, &BTreeSet::new())
            .iter()
            .map(|row| row.path.stem().to_owned())
            .collect();
        assert_eq!(shown, ["Plan", "Plan (copy)"]);
    }
}
