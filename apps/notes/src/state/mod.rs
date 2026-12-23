//! The state of the app: the open folder, its index, the open notes and what
//! is shown.

pub(crate) mod commands;
pub(crate) mod document;
mod documents;
mod files;
mod find;
mod images;
mod tasks;

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::fmt;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use rui::WindowCommand;
use rui::events::TimerId;
use rui::primitives::toast::{Queue, ToastData};
use rui::reactive::{Owner, Signal, effect, signal, untrack};
use rui::traits::OpenDialogOptions;
use rui::tree::TreeHandle;

use crate::config;
use crate::vault::index::Index;
use crate::vault::ops::Imported;
use crate::vault::{DiskFs, FileSystem, FsError, NotePath, SaveError};
use crate::worker::BlockingRunner;

use commands::Action;
use document::{Document, Load, SaveState, lock};
pub(crate) use files::{Row, rows};
pub(crate) use find::{Choice, Results};

/// Which of editor and preview are shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Mode {
    #[default]
    Editor,
    Split,
    Preview,
}

/// Whether the folder has been read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum Scan {
    #[default]
    Pending,
    Ready,
    Failed(String),
}

/// The dialog in front of the app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Dialog {
    NewNote {
        folder: NotePath,
    },
    NewFolder {
        folder: NotePath,
    },
    Rename {
        path: NotePath,
    },
    ConfirmTrash {
        path: NotePath,
    },
    /// A note changed on disk while it had edits.
    Conflict {
        doc: u64,
    },
    /// A note with edits was deleted on disk and its tab is being closed.
    Deleted {
        doc: u64,
    },
    /// The window cannot close because edits could not be written.
    Unsaved {
        message: String,
    },
}

/// The overlay for finding things.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Palette {
    QuickOpen,
    Search,
    Commands,
    /// Picks the folder to move a note or folder to.
    Move {
        path: NotePath,
    },
}

/// What a worker sends back.
enum Reply {
    Scanned {
        folder: u64,
        result: Result<Index, FsError>,
        changed: Vec<u64>,
    },
    Loaded {
        folder: u64,
        doc: u64,
        result: Result<Vec<u8>, FsError>,
    },
    Saved {
        folder: u64,
        doc: u64,
        revision: u64,
        result: Result<(), SaveError>,
    },
    Searched {
        generation: u64,
        results: Results,
    },
    Imported {
        folder: u64,
        imported: Imported,
    },
}

struct Inner {
    owner: Owner,
    runner: BlockingRunner,
    config: Option<std::path::PathBuf>,
    tree: RefCell<Option<TreeHandle>>,
    fs: RefCell<Option<Arc<dyn FileSystem>>>,
    /// Counts opened folders; replies for an earlier one are dropped.
    folder_generation: Cell<u64>,
    folder: Signal<Option<String>>,
    index: Signal<Arc<Index>>,
    scan: Signal<Scan>,
    scanning: Cell<bool>,
    scan_again: Cell<bool>,
    /// Saves made while a scan was running, applied on top of its result.
    saved_during_scan: RefCell<Vec<(NotePath, Vec<u8>)>>,
    next_document: Cell<u64>,
    documents: Signal<Vec<Rc<Document>>>,
    active: Signal<Option<u64>>,
    mode: Signal<Mode>,
    expanded: Signal<BTreeSet<NotePath>>,
    selected: Signal<Option<NotePath>>,
    dialog: Signal<Option<Dialog>>,
    input: Signal<String>,
    input_error: Signal<Option<String>>,
    palette: Signal<Option<Palette>>,
    query: Signal<String>,
    results: Signal<Results>,
    search_generation: Cell<u64>,
    search_timer: Cell<Option<TimerId>>,
    recent: RefCell<Vec<NotePath>>,
    /// Where to put the caret once a note from the search is on screen.
    jump: RefCell<Option<(u64, usize, String)>>,
    toasts: Queue,
    sidebar: Signal<bool>,
    discard_on_close: Cell<bool>,
    inbox: Signal<Vec<Reply>>,
}

/// The state behind [`app_view`](crate::app_view). Clones share it.
///
/// # Example
///
/// ```rust
/// use notes::{AppState, MemoryFs, thread_runner};
/// use std::sync::Arc;
///
/// let state = AppState::new(thread_runner(), None);
/// state.open(Arc::new(MemoryFs::new("Notes").with_file("a.md", "# A")));
/// assert_eq!(state.folder_name().as_deref(), Some("Notes"));
/// ```
#[derive(Clone)]
pub struct AppState(Rc<Inner>);

impl fmt::Debug for AppState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppState")
            .field("folder", &self.0.folder.get_untracked())
            .finish_non_exhaustive()
    }
}

/// Sets a signal only when the value differs, so nothing reruns for nothing.
fn set_changed<T: PartialEq + 'static>(signal: Signal<T>, value: T) {
    if signal.with_untracked(|old| *old != value) {
        signal.set(value);
    }
}

impl AppState {
    /// An app without a folder. `runner` runs the blocking work and `config`
    /// is where the last opened folder is remembered.
    ///
    /// # Example
    ///
    /// ```rust
    /// let state = notes::AppState::new(notes::thread_runner(), notes::config_dir());
    /// assert_eq!(state.folder_name(), None);
    /// ```
    pub fn new(runner: BlockingRunner, config: Option<std::path::PathBuf>) -> Self {
        let owner = Owner::new();
        let state = owner.with(|| {
            Self(Rc::new(Inner {
                owner: owner.clone(),
                runner,
                config,
                tree: RefCell::new(None),
                fs: RefCell::new(None),
                folder_generation: Cell::new(0),
                folder: signal(None),
                index: signal(Arc::default()),
                scan: signal(Scan::Pending),
                scanning: Cell::new(false),
                scan_again: Cell::new(false),
                saved_during_scan: RefCell::default(),
                next_document: Cell::new(0),
                documents: signal(Vec::new()),
                active: signal(None),
                mode: signal(Mode::default()),
                expanded: signal(BTreeSet::new()),
                selected: signal(None),
                dialog: signal(None),
                input: signal(String::new()),
                input_error: signal(None),
                palette: signal(None),
                query: signal(String::new()),
                results: signal(Results::default()),
                search_generation: Cell::new(0),
                search_timer: Cell::new(None),
                recent: RefCell::default(),
                jump: RefCell::new(None),
                toasts: Queue::new(),
                sidebar: signal(true),
                discard_on_close: Cell::new(false),
                inbox: signal(Vec::new()),
            }))
        });
        let weak = Rc::downgrade(&state.0);
        let inbox = state.0.inbox;
        owner.with(|| {
            effect(move || {
                if inbox.with(Vec::is_empty) {
                    return;
                }
                let Some(inner) = weak.upgrade() else {
                    return;
                };
                untrack(|| {
                    let mut replies = Vec::new();
                    inbox.update(|queue| replies = std::mem::take(queue));
                    let state = Self(inner);
                    for reply in replies {
                        state.apply(reply);
                    }
                });
            });
        });
        state
    }

    /// Opens the folder at `path` and remembers it for the next start. Returns
    /// `false` when it cannot be opened or the open notes cannot be saved.
    ///
    /// # Example
    ///
    /// ```rust
    /// let state = notes::AppState::new(notes::thread_runner(), None);
    /// assert!(!state.open_folder("/no/such/folder"));
    /// ```
    pub fn open_folder(&self, path: impl AsRef<Path>) -> bool {
        let fs = match DiskFs::open(path.as_ref()) {
            Ok(fs) => fs,
            Err(error) => {
                self.toast(
                    ToastData::error("Could not open the folder").description(error.to_string()),
                );
                return false;
            }
        };
        let root = fs.root().to_path_buf();
        if !self.open(Arc::new(fs)) {
            return false;
        }
        if let Some(config) = &self.0.config
            && let Err(error) = config::remember_folder(config, &root)
        {
            self.toast(
                ToastData::warning("The folder will not reopen on the next start")
                    .description(error.to_string()),
            );
        }
        true
    }

    /// Shows the notes of `fs`. Returns `false` when edits of the folder shown
    /// before cannot be saved; nothing changes then.
    ///
    /// # Example
    ///
    /// ```rust
    /// use std::sync::Arc;
    ///
    /// let state = notes::AppState::new(notes::thread_runner(), None);
    /// assert!(state.open(Arc::new(notes::MemoryFs::new("Work"))));
    /// ```
    pub fn open(&self, fs: Arc<dyn FileSystem>) -> bool {
        if !self.flush_all() {
            return false;
        }
        for document in self.0.documents.get_untracked() {
            self.drop_document(document.id);
        }
        let name = fs.name();
        self.0
            .folder_generation
            .set(self.0.folder_generation.get() + 1);
        *self.0.fs.borrow_mut() = Some(fs);
        self.0.recent.borrow_mut().clear();
        self.0.scanning.set(false);
        self.0.scan_again.set(false);
        self.0.index.set(Arc::default());
        self.0.expanded.set(BTreeSet::new());
        self.0.selected.set(None);
        self.0.dialog.set(None);
        self.0.palette.set(None);
        self.0.scan.set(Scan::Pending);
        self.0.folder.set(Some(name));
        self.rescan();
        true
    }

    /// Name of the open folder.
    ///
    /// # Example
    ///
    /// ```rust
    /// let state = notes::AppState::new(notes::thread_runner(), None);
    /// assert_eq!(state.folder_name(), None);
    /// ```
    pub fn folder_name(&self) -> Option<String> {
        self.0.folder.get_untracked()
    }

    /// Handles a chosen menu item. Returns `true` when the window should close.
    ///
    /// # Example
    ///
    /// ```rust
    /// let state = notes::AppState::new(notes::thread_runner(), None);
    /// assert!(state.menu("quit"));
    /// assert!(!state.menu("new-note"));
    /// ```
    pub fn menu(&self, id: &str) -> bool {
        match Action::from_id(id) {
            Some(Action::Quit) => true,
            Some(Action::CloseTab) if self.0.active.get_untracked().is_none() => true,
            Some(action) => {
                // A dialog answers first.
                if self.0.dialog.get_untracked().is_none() {
                    self.perform(action);
                }
                false
            }
            None => false,
        }
    }

    pub(crate) fn perform(&self, action: Action) {
        match action {
            Action::NewNote => self.ask_new_note(),
            Action::NewFolder => self.ask_new_folder(),
            Action::OpenFolder => self.choose_folder(),
            Action::Save => self.save_now(),
            Action::Rename => self.ask_rename(None),
            Action::Move => self.ask_move(None),
            Action::Trash => self.ask_trash(None),
            Action::CloseTab => {
                if let Some(id) = self.0.active.get_untracked() {
                    self.close(id);
                }
            }
            Action::QuickOpen => self.show_palette(Palette::QuickOpen),
            Action::SearchNotes => self.show_palette(Palette::Search),
            Action::CommandPalette => self.show_palette(Palette::Commands),
            Action::NextTab => self.cycle(1),
            Action::PreviousTab => self.cycle(-1),
            Action::ShowEditor => self.set_mode(Mode::Editor),
            Action::ShowSplit => self.set_mode(Mode::Split),
            Action::ShowPreview => self.set_mode(Mode::Preview),
            Action::ToggleSidebar => {
                let open = self.0.sidebar.get_untracked();
                self.0.sidebar.set(!open);
            }
            // The menu closes the window itself, see `menu`.
            Action::Quit => {}
        }
    }

    /// Writes all edits before the window closes. Returns `false` when that is
    /// not possible; the app then says why and stays open.
    ///
    /// # Example
    ///
    /// ```rust
    /// let state = notes::AppState::new(notes::thread_runner(), None);
    /// assert!(state.close_requested());
    /// ```
    pub fn close_requested(&self) -> bool {
        if self.0.discard_on_close.get() || self.flush_all() {
            return true;
        }
        // A conflict already shows its own dialog.
        if !matches!(self.0.dialog.get_untracked(), Some(Dialog::Conflict { .. })) {
            let names: Vec<String> = self
                .0
                .documents
                .get_untracked()
                .iter()
                .filter(|document| document.dirty())
                .map(|document| document.path.get_untracked().stem().to_string())
                .collect();
            self.0.dialog.set(Some(Dialog::Unsaved {
                message: format!("{} could not be written to disk.", names.join(", ")),
            }));
        }
        false
    }

    /// Lets the next close request succeed without saving.
    pub(crate) fn quit_without_saving(&self) -> WindowCommand {
        self.0.discard_on_close.set(true);
        self.0.dialog.set(None);
        WindowCommand::Close
    }

    pub(crate) fn attach(&self, tree: TreeHandle) {
        *self.0.tree.borrow_mut() = Some(tree);
    }

    pub(crate) fn tree(&self) -> Option<TreeHandle> {
        self.0.tree.borrow().clone()
    }

    fn fs(&self) -> Option<Arc<dyn FileSystem>> {
        self.0.fs.borrow().clone()
    }

    /// Runs `callback` after `delay`, or at once when there is no window.
    fn later(&self, delay: Duration, callback: impl FnOnce() + 'static) -> Option<TimerId> {
        match self.tree() {
            Some(tree) => Some(tree.schedule_at(tree.now() + delay, callback)),
            None => {
                callback();
                None
            }
        }
    }

    fn cancel(&self, timer: Option<TimerId>) {
        if let (Some(tree), Some(timer)) = (self.tree(), timer) {
            tree.cancel_timer(timer);
        }
    }

    fn background(&self, job: impl FnOnce() -> Reply + Send + 'static) {
        let sender = self.0.inbox.sender();
        (self.0.runner)(Box::new(move || {
            let reply = job();
            sender.update(move |queue| queue.push(reply));
        }));
    }

    fn apply(&self, reply: Reply) {
        match reply {
            Reply::Scanned {
                folder,
                result,
                changed,
            } => self.scanned(folder, result, &changed),
            Reply::Loaded {
                folder,
                doc,
                result,
            } => self.loaded(folder, doc, result),
            Reply::Saved {
                folder,
                doc,
                revision,
                result,
            } => {
                if folder == self.0.folder_generation.get()
                    && let Some(document) = self.document(doc)
                {
                    self.saved(&document, revision, result);
                }
            }
            Reply::Searched {
                generation,
                results,
            } => {
                if generation == self.0.search_generation.get() {
                    self.0.results.set(results);
                }
            }
            Reply::Imported { folder, imported } => {
                if folder == self.0.folder_generation.get() {
                    self.imported(imported);
                }
            }
        }
    }

    /// Reads the folder again in the background and checks the open notes.
    pub(crate) fn rescan(&self) {
        let Some(fs) = self.fs() else {
            return;
        };
        if self.0.scanning.replace(true) {
            self.0.scan_again.set(true);
            return;
        }
        self.0.saved_during_scan.borrow_mut().clear();
        let folder = self.0.folder_generation.get();
        let previous = self.0.index.get_untracked();
        let watched: Vec<_> = self
            .0
            .documents
            .get_untracked()
            .iter()
            .filter(|document| document.load.get_untracked() == Load::Ready)
            .map(|document| {
                (
                    document.id,
                    document.path.get_untracked(),
                    Arc::clone(&document.disk),
                )
            })
            .collect();
        self.background(move || {
            let result = Index::scan(fs.as_ref(), &previous);
            let changed = watched
                .into_iter()
                .filter(|(_, path, disk)| {
                    let disk = lock(disk);
                    fs.read(path).ok().as_ref() != Some(&disk.bytes)
                })
                .map(|(id, ..)| id)
                .collect();
            Reply::Scanned {
                folder,
                result,
                changed,
            }
        });
    }

    fn scanned(&self, folder: u64, result: Result<Index, FsError>, changed: &[u64]) {
        if folder != self.0.folder_generation.get() {
            return;
        }
        self.0.scanning.set(false);
        match result {
            Ok(mut index) => {
                for (path, bytes) in self.0.saved_during_scan.borrow_mut().drain(..) {
                    index = index.with_note(&path, &bytes);
                }
                self.0.index.set(Arc::new(index));
                set_changed(self.0.scan, Scan::Ready);
            }
            Err(error) => self.0.scan.set(Scan::Failed(error.to_string())),
        }
        // Deleted notes may have come back, so they are checked every time.
        for document in self.0.documents.get_untracked() {
            if changed.contains(&document.id)
                || document.state.get_untracked() == SaveState::Deleted
            {
                self.reconcile(&document);
            }
        }
        if self.0.scan_again.replace(false) {
            self.rescan();
        }
    }

    /// Records new content of a note in the index without a scan.
    fn index_note(&self, path: &NotePath, bytes: &[u8]) {
        if self.0.scanning.get() {
            self.0
                .saved_during_scan
                .borrow_mut()
                .push((path.clone(), bytes.to_vec()));
        }
        let index = self.0.index.get_untracked().with_note(path, bytes);
        self.0.index.set(Arc::new(index));
    }

    pub(crate) fn toast(&self, toast: ToastData) {
        self.0.toasts.push(toast);
    }

    /// Asks for a folder with the system dialog and opens it.
    pub(crate) fn choose_folder(&self) {
        let state = self.clone();
        rui::dialog::open_file_dialog(
            OpenDialogOptions {
                title: String::from("Open a notes folder"),
                select_directories: true,
                ..OpenDialogOptions::default()
            },
            Box::new(move |result| match result {
                Ok(Some(paths)) => {
                    if let Some(path) = paths.first() {
                        state.open_folder(path);
                    }
                }
                Ok(None) => {}
                Err(error) => state.toast(
                    ToastData::error("Could not show the folder dialog")
                        .description(error.to_string()),
                ),
            }),
        );
    }

    // Read access for the views.

    pub(crate) fn folder_signal(&self) -> Signal<Option<String>> {
        self.0.folder
    }

    pub(crate) fn index(&self) -> Signal<Arc<Index>> {
        self.0.index
    }

    pub(crate) fn scan(&self) -> Signal<Scan> {
        self.0.scan
    }

    pub(crate) fn documents(&self) -> Signal<Vec<Rc<Document>>> {
        self.0.documents
    }

    pub(crate) fn active(&self) -> Signal<Option<u64>> {
        self.0.active
    }

    pub(crate) fn mode(&self) -> Signal<Mode> {
        self.0.mode
    }

    pub(crate) fn set_mode(&self, mode: Mode) {
        set_changed(self.0.mode, mode);
    }

    pub(crate) fn expanded(&self) -> Signal<BTreeSet<NotePath>> {
        self.0.expanded
    }

    pub(crate) fn selected(&self) -> Signal<Option<NotePath>> {
        self.0.selected
    }

    pub(crate) fn dialog(&self) -> Signal<Option<Dialog>> {
        self.0.dialog
    }

    pub(crate) fn input(&self) -> Signal<String> {
        self.0.input
    }

    pub(crate) fn input_error(&self) -> Signal<Option<String>> {
        self.0.input_error
    }

    pub(crate) fn palette(&self) -> Signal<Option<Palette>> {
        self.0.palette
    }

    pub(crate) fn query(&self) -> Signal<String> {
        self.0.query
    }

    pub(crate) fn results(&self) -> Signal<Results> {
        self.0.results
    }

    pub(crate) fn recent(&self) -> Vec<NotePath> {
        self.0.recent.borrow().clone()
    }

    pub(crate) fn toasts(&self) -> Queue {
        self.0.toasts.clone()
    }

    pub(crate) fn sidebar(&self) -> Signal<bool> {
        self.0.sidebar
    }
}
