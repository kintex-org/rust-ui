//! Application state and the async data flow of the notes example.
//!
//! This module is the point of the example. All mutable state lives in
//! signals bundled in [`AppState`]; the views only read and write them.
//!
//! The threading model:
//!
//! - The UI thread never blocks. Every API call runs as a job on a worker
//!   thread, decided by the injected [`BlockingRunner`] ([`thread_runner`]
//!   in the app, a capturing runner in tests).
//! - List, create, update, and delete results travel back through a
//!   [`SignalSender`]: the worker pushes an [`ApiEvent`] into the `events`
//!   signal, which wakes the event loop; an effect on the UI thread applies
//!   the event. A generation counter drops stale list responses.
//! - The detail view uses [`resource`]: its loader awaits a oneshot
//!   ([`spawn_blocking`]) that the worker thread completes. `resource`
//!   cancels the previous load when the selection changes and discards late
//!   results on its own.
//! - The search input is debounced by 250 ms on the tree clock
//!   ([`TreeHandle::schedule_at`]), so typing does not fire a request per
//!   keystroke.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use rui::events::TimerId;
use rui::prelude::*;
use rui::primitives::toast::{Queue, ToastData};
use rui::reactive::{Resource, resource}; // used by the detail panel via `detail_resource`
use rui::tree::{NodeId, TreeHandle};
use rui::view::NodeRef;

use crate::api::{Api, ApiError, NewNote, Note, Page};
use crate::worker::{BlockingRunner, spawn_blocking, thread_runner};

/// How long the search input waits after the last keystroke before loading.
pub const DEBOUNCE: Duration = Duration::from_millis(250);

/// The load state of the note list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ListState {
    /// A request is in flight; the list shows a skeleton (first load) or a
    /// spinner (load more).
    Loading,
    /// The last request succeeded; `notes` holds the loaded items.
    Ready,
    /// The last request failed; the list shows the message and a retry button.
    Error(String),
}

/// The state of the create/edit dialog; `None` while the dialog is closed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditorState {
    /// The edited note id, or `None` when creating a new note.
    pub id: Option<u64>,
    /// The current title draft.
    pub title: String,
    /// The current body draft.
    pub body: String,
    /// The current done flag.
    pub done: bool,
    /// The validation error to display, if any.
    pub error: Option<String>,
}

/// One result delivered from a worker thread into the `events` signal.
#[derive(Clone, Debug)]
enum ApiEvent {
    List {
        generation: u64,
        replace: bool,
        result: Result<Page<Note>, ApiError>,
        latency_ms: u64,
    },
    Created {
        temp_id: u64,
        result: Result<Note, ApiError>,
        latency_ms: u64,
    },
    Updated {
        id: u64,
        result: Result<Note, ApiError>,
        latency_ms: u64,
    },
    Deleted {
        id: u64,
        result: Result<(), ApiError>,
        latency_ms: u64,
    },
}

impl ApiEvent {
    fn latency_ms(&self) -> u64 {
        match self {
            Self::List { latency_ms, .. }
            | Self::Created { latency_ms, .. }
            | Self::Updated { latency_ms, .. }
            | Self::Deleted { latency_ms, .. } => *latency_ms,
        }
    }
}

/// Validates a title draft; returns the error message to display.
///
/// # Example
///
/// ```rust
/// use notes_api::validate_title;
///
/// assert!(validate_title("Shopping").is_ok());
/// assert!(validate_title("   ").is_err());
/// assert!(validate_title(&"x".repeat(121)).is_err());
/// ```
pub fn validate_title(title: &str) -> Result<(), String> {
    let trimmed = title.trim();
    if trimmed.is_empty() {
        return Err(String::from("The title must not be empty."));
    }
    if trimmed.chars().count() > 120 {
        return Err(String::from("The title is too long (max. 120 characters)."));
    }
    Ok(())
}

/// The bundled signals and handles of the application.
///
/// Clone is cheap: every field is a `Copy` signal handle or an `Rc`. The views
/// read and write the state exclusively through this struct, which keeps the
/// logic testable without mounting any view.
///
/// # Example
///
/// ```rust
/// use notes_api::{AppState, FakeApi};
/// use std::sync::Arc;
///
/// let state = AppState::new(Arc::new(FakeApi::new()));
/// assert_eq!(state.request_count.get(), 0);
/// assert!(state.notes.get().is_empty());
/// ```
#[derive(Clone)]
pub struct AppState {
    /// The API implementation the app talks to.
    pub api: Arc<dyn Api>,
    /// Where blocking jobs run; inject a capturing runner in tests.
    pub runner: BlockingRunner,
    /// The loaded notes, newest first; optimistic creates insert at the top.
    pub notes: Signal<Vec<Note>>,
    /// The load state of the list.
    pub list_state: Signal<ListState>,
    /// The raw text of the search field.
    pub search_text: Signal<String>,
    /// The committed search query that drives the list requests.
    pub query: Signal<String>,
    /// The total number of notes matching the query, as reported by the server.
    pub total: Signal<usize>,
    /// Whether more pages exist after the loaded ones.
    pub has_more: Signal<bool>,
    /// The number of pages loaded for the current query.
    pub loaded_pages: Signal<u32>,
    /// The selected note id, if any.
    pub selected: Signal<Option<u64>>,
    /// Bumped to retry a failed detail load.
    pub detail_retry: Signal<u64>,
    /// The create/edit dialog state; `None` while closed.
    pub editor: Signal<Option<EditorState>>,
    /// The note id pending delete confirmation; `None` while closed.
    pub confirm_delete: Signal<Option<u64>>,
    /// How many requests were started since app start.
    pub request_count: Signal<u64>,
    /// The latency of the last completed request, in milliseconds.
    pub last_latency_ms: Signal<u64>,
    /// Whether the last request failed (the "offline" indicator).
    pub offline: Signal<bool>,
    /// Whether the dark theme is active.
    pub dark: Signal<bool>,
    /// The toast queue shared with the toast provider.
    pub toasts: Queue,
    /// The search field, focused by Cmd/Ctrl+F.
    pub search_ref: NodeRef,
    /// The tree handle captured at mount, used for the debounce timer.
    pub handle: Rc<RefCell<Option<TreeHandle>>>,
    /// The root node id captured at mount, refocused after dialogs close.
    pub root_node: Rc<Cell<Option<NodeId>>>,
    /// The pending debounce timer, if any.
    debounce_timer: Rc<Cell<Option<TimerId>>>,
    /// The generation of the newest list request; older responses are dropped.
    list_generation: Rc<Cell<u64>>,
    /// Results pushed by worker threads; applied by an effect on the UI thread.
    events: Signal<Vec<ApiEvent>>,
    /// The next temporary id for optimistic creates, counting down from `u64::MAX`.
    next_temp_id: Rc<Cell<u64>>,
}

impl AppState {
    /// Creates the state with the production runner (one worker thread per job).
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes_api::{AppState, FakeApi};
    /// use std::sync::Arc;
    ///
    /// let state = AppState::new(Arc::new(FakeApi::new()));
    /// assert!(!state.offline.get());
    /// ```
    pub fn new(api: Arc<dyn Api>) -> Self {
        Self::with_runner(api, thread_runner())
    }

    /// Creates the state with an injected runner; tests capture the jobs.
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes_api::worker::BlockingRunner;
    /// use notes_api::{AppState, FakeApi, Note, Page};
    /// use std::rc::Rc;
    /// use std::sync::Arc;
    ///
    /// let fake = FakeApi::new();
    /// fake.push_list(Ok(Page::new(vec![Note::new(1, "A", "", false)], 1, 20, 1)));
    /// // An inline runner keeps the example deterministic.
    /// let runner: BlockingRunner = Rc::new(|job| job());
    /// let state = AppState::with_runner(Arc::new(fake), runner);
    /// state.refresh();
    /// rui::reactive::run_ready_tasks();
    /// assert_eq!(state.notes.get().len(), 1);
    /// assert_eq!(state.request_count.get(), 1);
    /// ```
    pub fn with_runner(api: Arc<dyn Api>, runner: BlockingRunner) -> Self {
        let state = Self {
            api,
            runner,
            notes: signal(Vec::new()),
            list_state: signal(ListState::Ready),
            search_text: signal(String::new()),
            query: signal(String::new()),
            total: signal(0),
            has_more: signal(false),
            loaded_pages: signal(0),
            selected: signal(None),
            detail_retry: signal(0),
            editor: signal(None),
            confirm_delete: signal(None),
            request_count: signal(0),
            last_latency_ms: signal(0),
            offline: signal(false),
            dark: signal(false),
            toasts: Queue::new(),
            search_ref: NodeRef::new(),
            handle: Rc::new(RefCell::new(None)),
            root_node: Rc::new(Cell::new(None)),
            debounce_timer: Rc::new(Cell::new(None)),
            list_generation: Rc::new(Cell::new(0)),
            events: signal(Vec::new()),
            next_temp_id: Rc::new(Cell::new(u64::MAX)),
        };
        state.spawn_event_processor();
        state
    }

    /// Starts the effect that applies worker-thread results on the UI thread.
    fn spawn_event_processor(&self) {
        let state = self.clone();
        let events = self.events;
        let _effect = effect(move || {
            let pending = events.get();
            if pending.is_empty() {
                return;
            }
            events.set(Vec::new());
            for event in pending {
                state.apply_event(event);
            }
        });
    }

    /// Applies one delivered event; stale list responses are dropped here.
    fn apply_event(&self, event: ApiEvent) {
        self.last_latency_ms.set(event.latency_ms());
        match event {
            ApiEvent::List {
                generation,
                replace,
                result,
                ..
            } => {
                if generation != self.list_generation.get() {
                    // A newer search or page request superseded this one.
                    return;
                }
                match result {
                    Ok(page) => {
                        self.offline.set(false);
                        if replace {
                            self.notes.set(page.items.clone());
                        } else {
                            let mut items = page.items.clone();
                            self.notes.update(|notes| notes.append(&mut items));
                        }
                        self.loaded_pages.set(page.page);
                        self.total.set(page.total);
                        self.has_more.set(page.has_more());
                        self.list_state.set(ListState::Ready);
                    }
                    Err(error) => {
                        self.offline.set(true);
                        self.list_state.set(ListState::Error(error.to_string()));
                    }
                }
            }
            ApiEvent::Created {
                temp_id, result, ..
            } => match result {
                Ok(note) => {
                    self.offline.set(false);
                    if self.matches_query(&note.title, &note.body) {
                        self.notes.update(|notes| {
                            if let Some(slot) = notes.iter_mut().find(|note| note.id == temp_id) {
                                *slot = note.clone();
                            }
                        });
                    } else {
                        // The note does not match the active search filter;
                        // the optimistic row must not stay in the list.
                        self.notes
                            .update(|notes| notes.retain(|note| note.id != temp_id));
                    }
                    self.toast("Note created");
                }
                Err(error) => {
                    // Rollback: the optimistic note disappears again.
                    self.offline.set(true);
                    self.notes
                        .update(|notes| notes.retain(|note| note.id != temp_id));
                    self.toast_error(&format!("Create failed: {error}"));
                }
            },
            ApiEvent::Updated { id, result, .. } => match result {
                Ok(note) => {
                    self.offline.set(false);
                    if self.matches_query(&note.title, &note.body) {
                        self.notes.update(|notes| {
                            if let Some(slot) = notes.iter_mut().find(|note| note.id == id) {
                                *slot = note.clone();
                            }
                        });
                    } else {
                        // The saved note no longer matches the active search
                        // filter, so it leaves the filtered list.
                        self.notes
                            .update(|notes| notes.retain(|note| note.id != id));
                    }
                    // Reload the detail view so it shows the saved fields.
                    self.detail_retry.update(|retry| *retry += 1);
                    self.toast("Note saved");
                }
                Err(error) => {
                    self.offline.set(true);
                    self.toast_error(&format!("Save failed: {error}"));
                }
            },
            ApiEvent::Deleted { id, result, .. } => match result {
                Ok(()) => {
                    self.offline.set(false);
                    self.notes
                        .update(|notes| notes.retain(|note| note.id != id));
                    if self.selected.get_untracked() == Some(id) {
                        self.selected.set(None);
                    }
                    self.toast("Note deleted");
                }
                Err(error) => {
                    self.offline.set(true);
                    self.toast_error(&format!("Delete failed: {error}"));
                }
            },
        }
    }

    /// Starts the first page load for the current query (initial load, new
    /// search, retry).
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes_api::worker::BlockingRunner;
    /// use notes_api::{AppState, FakeApi, Note, Page};
    /// use std::rc::Rc;
    /// use std::sync::Arc;
    ///
    /// let fake = FakeApi::new();
    /// fake.push_list(Ok(Page::new(vec![Note::new(1, "A", "", false)], 1, 20, 1)));
    /// let runner: BlockingRunner = Rc::new(|job| job());
    /// let state = AppState::with_runner(Arc::new(fake), runner);
    /// state.refresh();
    /// rui::reactive::run_ready_tasks();
    /// assert_eq!(state.list_state.get(), notes_api::ListState::Ready);
    /// ```
    pub fn refresh(&self) {
        let generation = self.list_generation.get() + 1;
        self.list_generation.set(generation);
        self.notes.set(Vec::new());
        self.loaded_pages.set(0);
        self.list_state.set(ListState::Loading);
        self.start_list_request(generation, true);
    }

    /// Loads the next page and appends it to the list.
    ///
    /// Does nothing while a request is in flight or no more pages exist.
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes_api::worker::BlockingRunner;
    /// use notes_api::{AppState, FakeApi, Note, Page};
    /// use std::rc::Rc;
    /// use std::sync::Arc;
    ///
    /// let fake = FakeApi::new();
    /// fake.push_list(Ok(Page::new(vec![Note::new(2, "B", "", false)], 1, 1, 2)));
    /// fake.push_list(Ok(Page::new(vec![Note::new(1, "A", "", false)], 2, 1, 2)));
    /// let runner: BlockingRunner = Rc::new(|job| job());
    /// let state = AppState::with_runner(Arc::new(fake), runner);
    /// state.refresh();
    /// rui::reactive::run_ready_tasks();
    /// assert!(state.has_more.get());
    /// state.load_more();
    /// rui::reactive::run_ready_tasks();
    /// assert_eq!(state.notes.get().len(), 2);
    /// assert!(!state.has_more.get());
    /// ```
    pub fn load_more(&self) {
        if !self.has_more.get_untracked()
            || matches!(self.list_state.get_untracked(), ListState::Loading)
        {
            return;
        }
        let generation = self.list_generation.get() + 1;
        self.list_generation.set(generation);
        self.list_state.set(ListState::Loading);
        self.start_list_request(generation, false);
    }

    /// Runs the blocking list call on a worker thread and delivers the result
    /// through the `events` signal.
    fn start_list_request(&self, generation: u64, replace: bool) {
        let query = self.query.get_untracked();
        let page = if replace {
            1
        } else {
            self.loaded_pages.get_untracked() + 1
        };
        self.request_count.update(|count| *count += 1);
        let sender = self.events.sender();
        let api = self.api.clone();
        (self.runner)(Box::new(move || {
            let start = Instant::now();
            let result = api.list(&query, page);
            let latency_ms = start.elapsed().as_millis() as u64;
            sender.update(move |events| {
                events.push(ApiEvent::List {
                    generation,
                    replace,
                    result,
                    latency_ms,
                });
            });
        }));
    }

    /// Handles a keystroke in the search field: stores the text and restarts
    /// the debounce timer on the tree clock.
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes_api::{AppState, FakeApi};
    /// use std::sync::Arc;
    ///
    /// let state = AppState::new(Arc::new(FakeApi::new()));
    /// // Without a mounted view there is no tree handle, so no timer starts.
    /// state.on_search_input(String::from("abc"));
    /// assert_eq!(state.search_text.get(), "abc");
    /// ```
    pub fn on_search_input(&self, text: String) {
        self.search_text.set(text);
        let Some(handle) = self.handle.borrow().clone() else {
            return;
        };
        if let Some(id) = self.debounce_timer.take() {
            handle.cancel_timer(id);
        }
        let state = self.clone();
        let deadline = handle.now() + DEBOUNCE;
        let id = handle.schedule_at(deadline, move || {
            state.debounce_timer.set(None);
            state.commit_search();
        });
        self.debounce_timer.set(Some(id));
    }

    /// Applies the debounced search text: commits the query and reloads.
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes_api::worker::BlockingRunner;
    /// use notes_api::{AppState, FakeApi, Page};
    /// use std::rc::Rc;
    /// use std::sync::Arc;
    ///
    /// let fake = FakeApi::new();
    /// fake.push_list(Ok(Page::new(vec![], 1, 20, 0)));
    /// let runner: BlockingRunner = Rc::new(|job| job());
    /// let state = AppState::with_runner(Arc::new(fake), runner);
    /// state.search_text.set(String::from("new"));
    /// state.commit_search();
    /// assert_eq!(state.query.get(), "new");
    /// ```
    pub fn commit_search(&self) {
        let text = self.search_text.get_untracked();
        if text == self.query.get_untracked() {
            return;
        }
        self.query.set(text);
        self.refresh();
    }

    /// Selects a note; the detail view reloads through its `resource`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes_api::{AppState, FakeApi};
    /// use std::sync::Arc;
    ///
    /// let state = AppState::new(Arc::new(FakeApi::new()));
    /// state.select(7);
    /// assert_eq!(state.selected.get(), Some(7));
    /// ```
    pub fn select(&self, id: u64) {
        self.selected.set(Some(id));
    }

    /// Opens the create dialog with empty drafts.
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes_api::{AppState, FakeApi};
    /// use std::sync::Arc;
    ///
    /// let state = AppState::new(Arc::new(FakeApi::new()));
    /// state.open_create();
    /// let editor = state.editor.get().expect("dialog open");
    /// assert_eq!(editor.id, None);
    /// ```
    pub fn open_create(&self) {
        self.editor.set(Some(EditorState {
            id: None,
            title: String::new(),
            body: String::new(),
            done: false,
            error: None,
        }));
    }

    /// Opens the edit dialog for a note with its current fields as drafts.
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes_api::worker::BlockingRunner;
    /// use notes_api::{AppState, FakeApi, Note, Page};
    /// use std::rc::Rc;
    /// use std::sync::Arc;
    ///
    /// let fake = FakeApi::new();
    /// fake.push_list(Ok(Page::new(vec![Note::new(1, "A", "Text", false)], 1, 20, 1)));
    /// let runner: BlockingRunner = Rc::new(|job| job());
    /// let state = AppState::with_runner(Arc::new(fake), runner);
    /// state.refresh();
    /// rui::reactive::run_ready_tasks();
    /// state.open_edit(1);
    /// assert_eq!(state.editor.get().expect("open").title, "A");
    /// ```
    pub fn open_edit(&self, id: u64) {
        let Some(note) = self
            .notes
            .get_untracked()
            .iter()
            .find(|note| note.id == id)
            .cloned()
        else {
            return;
        };
        self.editor.set(Some(EditorState {
            id: Some(id),
            title: note.title,
            body: note.body,
            done: note.done,
            error: None,
        }));
    }

    /// Closes the create/edit dialog without saving.
    ///
    /// Focus returns to the app root when the dialog leaves the tree (see
    /// the refocus cleanup in the dialog body), because the dialog
    /// primitives return focus to their trigger, which controlled dialogs
    /// do not have.
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes_api::{AppState, FakeApi};
    /// use std::sync::Arc;
    ///
    /// let state = AppState::new(Arc::new(FakeApi::new()));
    /// state.open_create();
    /// state.close_editor();
    /// assert!(state.editor.get().is_none());
    /// ```
    pub fn close_editor(&self) {
        self.editor.set(None);
    }

    /// Moves keyboard focus back to the app root, so the global shortcuts
    /// keep working after a dialog closed.
    ///
    /// The request is queued and applied on the next frame; call it when the
    /// dialog subtree is disposed (the dialog bodies do this in an
    /// `on_cleanup`), because the modal focus trap rejects focus changes
    /// while the dialog is still mounted. Does nothing before the view
    /// captured the tree handle at mount.
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes_api::{AppState, FakeApi};
    /// use std::sync::Arc;
    ///
    /// let state = AppState::new(Arc::new(FakeApi::new()));
    /// // Without a mounted view there is nothing to focus; this must not panic.
    /// state.refocus_root();
    /// ```
    pub fn refocus_root(&self) {
        let Some(handle) = self.handle.borrow().clone() else {
            return;
        };
        let Some(root) = self.root_node.get() else {
            return;
        };
        handle.request_focus(root, false);
    }

    /// Updates a draft field of the open dialog.
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes_api::{AppState, FakeApi};
    /// use std::sync::Arc;
    ///
    /// let state = AppState::new(Arc::new(FakeApi::new()));
    /// state.open_create();
    /// state.update_draft(|editor| editor.title = String::from("New"));
    /// assert_eq!(state.editor.get().expect("open").title, "New");
    /// ```
    pub fn update_draft(&self, update: impl FnOnce(&mut EditorState)) {
        self.editor.update(|editor| {
            if let Some(editor) = editor.as_mut() {
                update(editor);
            }
        });
    }

    /// Validates and submits the open dialog: creates optimistically or
    /// updates, then closes the dialog.
    ///
    /// A validation error keeps the dialog open and shows the message.
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes_api::worker::BlockingRunner;
    /// use notes_api::{AppState, FakeApi, Note};
    /// use std::rc::Rc;
    /// use std::sync::Arc;
    ///
    /// let fake = FakeApi::new();
    /// fake.push_create(Ok(Note::new(9, "New", "", false)));
    /// let runner: BlockingRunner = Rc::new(|job| job());
    /// let state = AppState::with_runner(Arc::new(fake), runner);
    /// state.open_create();
    /// state.update_draft(|editor| editor.title = String::from("New"));
    /// state.submit_editor();
    /// // The optimistic note is already in the list ...
    /// assert_eq!(state.notes.get().len(), 1);
    /// rui::reactive::run_ready_tasks();
    /// // ... and replaced by the server note once the response arrives.
    /// assert_eq!(state.notes.get()[0].id, 9);
    /// ```
    pub fn submit_editor(&self) {
        let Some(editor) = self.editor.get_untracked() else {
            return;
        };
        if let Err(message) = validate_title(&editor.title) {
            self.update_draft(|draft| draft.error = Some(message));
            return;
        }
        match editor.id {
            None => self.create_note(&editor),
            Some(id) => self.update_note(id, &editor),
        }
        self.editor.set(None);
    }

    /// Creates a note optimistically: it appears in the list immediately and
    /// is replaced by the server note on success or removed on error.
    ///
    /// The optimistic row only enters the list when it matches the active
    /// search filter ([`AppState::matches_query`]), mirroring the server's
    /// predicate; the create request runs either way.
    fn create_note(&self, editor: &EditorState) {
        let temp_id = self.alloc_temp_id();
        let draft = NewNote::new(editor.title.trim(), editor.body.clone(), editor.done);
        if self.matches_query(&draft.title, &draft.body) {
            self.notes.update(|notes| {
                notes.insert(
                    0,
                    Note::new(temp_id, draft.title.clone(), draft.body.clone(), draft.done),
                );
            });
        }
        self.request_count.update(|count| *count += 1);
        let sender = self.events.sender();
        let api = self.api.clone();
        (self.runner)(Box::new(move || {
            let start = Instant::now();
            let result = api.create(&draft);
            let latency_ms = start.elapsed().as_millis() as u64;
            sender.update(move |events| {
                events.push(ApiEvent::Created {
                    temp_id,
                    result,
                    latency_ms,
                });
            });
        }));
    }

    /// Saves an edited note; the list and detail view update on success.
    fn update_note(&self, id: u64, editor: &EditorState) {
        let draft = NewNote::new(editor.title.trim(), editor.body.clone(), editor.done);
        self.request_count.update(|count| *count += 1);
        let sender = self.events.sender();
        let api = self.api.clone();
        (self.runner)(Box::new(move || {
            let start = Instant::now();
            let result = api.update(id, &draft);
            let latency_ms = start.elapsed().as_millis() as u64;
            sender.update(move |events| {
                events.push(ApiEvent::Updated {
                    id,
                    result,
                    latency_ms,
                });
            });
        }));
    }

    /// Opens the delete confirmation for the selected note.
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes_api::{AppState, FakeApi};
    /// use std::sync::Arc;
    ///
    /// let state = AppState::new(Arc::new(FakeApi::new()));
    /// state.select(3);
    /// state.request_delete();
    /// assert_eq!(state.confirm_delete.get(), Some(3));
    /// ```
    pub fn request_delete(&self) {
        if let Some(id) = self.selected.get_untracked() {
            self.confirm_delete.set(Some(id));
        }
    }

    /// Closes the delete confirmation without deleting.
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes_api::{AppState, FakeApi};
    /// use std::sync::Arc;
    ///
    /// let state = AppState::new(Arc::new(FakeApi::new()));
    /// state.select(3);
    /// state.request_delete();
    /// state.cancel_delete();
    /// assert!(state.confirm_delete.get().is_none());
    /// ```
    pub fn cancel_delete(&self) {
        self.confirm_delete.set(None);
    }

    /// Deletes the confirmed note after the dialog's action ran.
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes_api::worker::BlockingRunner;
    /// use notes_api::{AppState, FakeApi, Note, Page};
    /// use std::rc::Rc;
    /// use std::sync::Arc;
    ///
    /// let fake = FakeApi::new();
    /// fake.push_list(Ok(Page::new(vec![Note::new(1, "A", "", false)], 1, 20, 1)));
    /// fake.push_delete(Ok(()));
    /// let runner: BlockingRunner = Rc::new(|job| job());
    /// let state = AppState::with_runner(Arc::new(fake), runner);
    /// state.refresh();
    /// rui::reactive::run_ready_tasks();
    /// state.select(1);
    /// state.request_delete();
    /// state.confirm_delete();
    /// rui::reactive::run_ready_tasks();
    /// assert!(state.notes.get().is_empty());
    /// assert_eq!(state.selected.get(), None);
    /// ```
    pub fn confirm_delete(&self) {
        let Some(id) = self.confirm_delete.get_untracked() else {
            return;
        };
        self.confirm_delete.set(None);
        self.request_count.update(|count| *count += 1);
        let sender = self.events.sender();
        let api = self.api.clone();
        (self.runner)(Box::new(move || {
            let start = Instant::now();
            let result = api.delete(id);
            let latency_ms = start.elapsed().as_millis() as u64;
            sender.update(move |events| {
                events.push(ApiEvent::Deleted {
                    id,
                    result,
                    latency_ms,
                });
            });
        }));
    }

    /// Toggles between the light and dark theme.
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes_api::{AppState, FakeApi};
    /// use std::sync::Arc;
    ///
    /// let state = AppState::new(Arc::new(FakeApi::new()));
    /// state.toggle_dark();
    /// assert!(state.dark.get());
    /// ```
    pub fn toggle_dark(&self) {
        self.dark.update(|dark| *dark = !*dark);
    }

    /// Pushes an info toast.
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes_api::{AppState, FakeApi};
    /// use std::sync::Arc;
    ///
    /// let state = AppState::new(Arc::new(FakeApi::new()));
    /// state.toast("Saved");
    /// assert_eq!(state.toasts.len(), 1);
    /// ```
    pub fn toast(&self, title: &str) {
        self.toasts.push(ToastData::info(title));
    }

    /// Pushes an error toast.
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes_api::{AppState, FakeApi};
    /// use std::sync::Arc;
    ///
    /// let state = AppState::new(Arc::new(FakeApi::new()));
    /// state.toast_error("Failed");
    /// assert_eq!(state.toasts.len(), 1);
    /// ```
    pub fn toast_error(&self, title: &str) {
        self.toasts.push(ToastData::error(title));
    }

    /// Allocates a temporary id for an optimistic create.
    fn alloc_temp_id(&self) -> u64 {
        let id = self.next_temp_id.get();
        self.next_temp_id.set(id.wrapping_sub(1));
        id
    }

    /// Whether a note with the given title and body matches the committed
    /// search query, using the same predicate as the server: an empty query
    /// matches everything, otherwise the title or the body must contain the
    /// query (case-insensitive).
    fn matches_query(&self, title: &str, body: &str) -> bool {
        let query = self.query.get_untracked().to_lowercase();
        query.is_empty()
            || title.to_lowercase().contains(&query)
            || body.to_lowercase().contains(&query)
    }

    /// The detail resource for the current selection.
    ///
    /// The loader reads `selected` and `detail_retry`, so changing either
    /// starts a new load; `resource` cancels the previous task and discards
    /// late results. The blocking `get` runs through [`spawn_blocking`] on a
    /// worker thread and resolves the returned future via a oneshot.
    ///
    /// Call this from the detail panel's component body so the resource
    /// belongs to the panel's owner.
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes_api::worker::BlockingRunner;
    /// use notes_api::{AppState, FakeApi, Note};
    /// use rui::reactive::ResourceState;
    /// use std::rc::Rc;
    /// use std::sync::Arc;
    ///
    /// let fake = FakeApi::new();
    /// fake.push_get(Ok(Note::new(1, "A", "", false)));
    /// let runner: BlockingRunner = Rc::new(|job| job());
    /// let state = AppState::with_runner(Arc::new(fake), runner);
    /// let detail = state.detail_resource();
    /// state.select(1);
    /// rui::reactive::run_ready_tasks();
    /// assert!(matches!(detail.state(), ResourceState::Ready(Some(Ok(_)))));
    /// ```
    pub fn detail_resource(&self) -> Resource<Option<Result<Note, ApiError>>> {
        let state = self.clone();
        resource(move || {
            let id = state.selected.get();
            let retry = state.detail_retry.get();
            if id.is_some() {
                // Every reload is a request; the status bar counts it.
                state.request_count.update(|count| *count += 1);
            }
            let api = state.api.clone();
            let runner = state.runner.clone();
            async move {
                let _ = retry;
                match id {
                    None => None,
                    Some(id) => Some(spawn_blocking(&runner, move || api.get(id)).await),
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::FakeApi;

    /// The captured jobs of a test runner.
    type Jobs = Rc<RefCell<Vec<Box<dyn FnOnce() + Send>>>>;

    fn inline_runner() -> BlockingRunner {
        Rc::new(|job| job())
    }

    fn pump() {
        rui::reactive::run_ready_tasks();
    }

    #[test]
    fn validate_title_checks_empty_and_length() {
        assert!(validate_title("Ok").is_ok());
        assert!(validate_title("  x  ").is_ok());
        assert_eq!(
            validate_title("").unwrap_err(),
            "The title must not be empty."
        );
        assert!(validate_title(&"x".repeat(120)).is_ok());
        assert!(validate_title(&"x".repeat(121)).is_err());
    }

    #[test]
    fn refresh_loads_the_first_page() {
        let fake = FakeApi::new();
        fake.push_list(Ok(Page::new(vec![Note::new(1, "A", "", false)], 1, 20, 1)));
        let state = AppState::with_runner(Arc::new(fake.clone()), inline_runner());
        state.refresh();
        assert!(matches!(
            state.list_state.get_untracked(),
            ListState::Loading
        ));
        pump();
        assert_eq!(state.list_state.get_untracked(), ListState::Ready);
        assert_eq!(state.notes.get_untracked().len(), 1);
        assert_eq!(state.request_count.get_untracked(), 1);
        assert!(!state.offline.get_untracked());
        assert_eq!(
            fake.requests(),
            vec![crate::api::RecordedRequest::List {
                query: String::new(),
                page: 1
            }]
        );
    }

    #[test]
    fn list_errors_set_the_error_state_and_offline_flag() {
        let fake = FakeApi::new();
        fake.push_list(Err(ApiError::Status(500)));
        let state = AppState::with_runner(Arc::new(fake), inline_runner());
        state.refresh();
        pump();
        assert_eq!(
            state.list_state.get_untracked(),
            ListState::Error(String::from("HTTP status 500"))
        );
        assert!(state.offline.get_untracked());
    }

    #[test]
    fn stale_list_responses_are_dropped() {
        let fake = FakeApi::new();
        // The jobs run in reverse order below, so the scripts are pushed in
        // execution order: the newer request answers first.
        fake.push_list(Ok(Page::new(
            vec![Note::new(2, "new", "", false)],
            1,
            20,
            1,
        )));
        fake.push_list(Ok(Page::new(
            vec![Note::new(1, "old", "", false)],
            1,
            20,
            1,
        )));
        // A runner that keeps the jobs lets the test decide the order.
        let jobs: Jobs = Rc::new(RefCell::new(Vec::new()));
        let captured = jobs.clone();
        let runner: BlockingRunner = Rc::new(move |job| captured.borrow_mut().push(job));
        let state = AppState::with_runner(Arc::new(fake), runner);
        state.refresh();
        state.query.set(String::from("new"));
        state.refresh();
        assert_eq!(jobs.borrow().len(), 2);
        // The older response arrives last and must be dropped.
        let second = jobs.borrow_mut().pop().expect("second job");
        let first = jobs.borrow_mut().pop().expect("first job");
        second();
        first();
        pump();
        let titles: Vec<String> = state
            .notes
            .get_untracked()
            .iter()
            .map(|note| note.title.clone())
            .collect();
        assert_eq!(titles, vec![String::from("new")]);
    }

    #[test]
    fn commit_search_ignores_unchanged_queries() {
        let fake = FakeApi::new();
        let state = AppState::with_runner(Arc::new(fake.clone()), inline_runner());
        state.commit_search();
        assert!(
            fake.requests().is_empty(),
            "no request for an unchanged query"
        );
    }

    #[test]
    fn create_is_optimistic_and_rolls_back_on_error() {
        let fake = FakeApi::new();
        fake.push_create(Err(ApiError::Timeout));
        let state = AppState::with_runner(Arc::new(fake), inline_runner());
        state.open_create();
        state.update_draft(|editor| editor.title = String::from("New"));
        state.submit_editor();
        assert_eq!(state.notes.get_untracked().len(), 1, "optimistic note");
        assert!(state.editor.get_untracked().is_none(), "dialog closed");
        pump();
        assert!(state.notes.get_untracked().is_empty(), "rolled back");
        assert!(state.offline.get_untracked());
        assert_eq!(state.toasts.len(), 1, "error toast");
    }

    #[test]
    fn create_replaces_the_optimistic_note_on_success() {
        let fake = FakeApi::new();
        fake.push_create(Ok(Note::new(42, "New", "", false)));
        let state = AppState::with_runner(Arc::new(fake), inline_runner());
        state.open_create();
        state.update_draft(|editor| editor.title = String::from("New"));
        state.submit_editor();
        let temp_id = state.notes.get_untracked()[0].id;
        assert!(
            temp_id > 1_000_000,
            "temporary id counts down from u64::MAX"
        );
        pump();
        assert_eq!(state.notes.get_untracked()[0].id, 42);
    }

    #[test]
    fn optimistic_create_skips_notes_that_do_not_match_the_query() {
        let fake = FakeApi::new();
        fake.push_list(Ok(Page::new(
            vec![Note::new(1, "Alpha", "", false)],
            1,
            20,
            1,
        )));
        fake.push_list(Ok(Page::new(
            vec![Note::new(1, "Alpha", "", false)],
            1,
            20,
            1,
        )));
        fake.push_create(Ok(Note::new(9, "Beta", "", false)));
        let state = AppState::with_runner(Arc::new(fake.clone()), inline_runner());
        state.refresh();
        pump();
        state.search_text.set(String::from("alpha"));
        state.commit_search();
        pump();
        assert_eq!(state.query.get_untracked(), "alpha");

        // A note that does not match the filter never enters the list,
        // neither optimistically nor with the server response.
        state.open_create();
        state.update_draft(|editor| editor.title = String::from("Beta"));
        state.submit_editor();
        assert!(
            state
                .notes
                .get_untracked()
                .iter()
                .all(|note| note.title != "Beta"),
            "no optimistic row for a non-matching note"
        );
        pump();
        assert!(
            state
                .notes
                .get_untracked()
                .iter()
                .all(|note| note.title != "Beta"),
            "the response does not add a non-matching note either"
        );
        assert!(
            fake.requests()
                .iter()
                .any(|request| matches!(request, crate::api::RecordedRequest::Create { .. })),
            "the create request still ran"
        );
    }

    #[test]
    fn optimistic_create_inserts_notes_that_match_the_query() {
        let fake = FakeApi::new();
        fake.push_list(Ok(Page::new(
            vec![Note::new(1, "Alpha", "", false)],
            1,
            20,
            1,
        )));
        fake.push_list(Ok(Page::new(
            vec![Note::new(1, "Alpha", "", false)],
            1,
            20,
            1,
        )));
        fake.push_create(Ok(Note::new(9, "Alpha new", "", false)));
        let state = AppState::with_runner(Arc::new(fake), inline_runner());
        state.refresh();
        pump();
        state.search_text.set(String::from("alpha"));
        state.commit_search();
        pump();

        state.open_create();
        state.update_draft(|editor| editor.title = String::from("Alpha new"));
        state.submit_editor();
        assert_eq!(
            state.notes.get_untracked()[0].title,
            "Alpha new",
            "the matching note shows optimistically"
        );
        pump();
        assert_eq!(
            state.notes.get_untracked()[0].id,
            9,
            "the server note replaced the optimistic row"
        );
    }

    #[test]
    fn update_removes_notes_that_no_longer_match_the_query() {
        let fake = FakeApi::new();
        fake.push_list(Ok(Page::new(
            vec![Note::new(1, "Alpha", "", false)],
            1,
            20,
            1,
        )));
        fake.push_list(Ok(Page::new(
            vec![Note::new(1, "Alpha", "", false)],
            1,
            20,
            1,
        )));
        fake.push_update(Ok(Note::new(1, "Beta", "", false)));
        let state = AppState::with_runner(Arc::new(fake), inline_runner());
        state.refresh();
        pump();
        state.search_text.set(String::from("alpha"));
        state.commit_search();
        pump();

        state.open_edit(1);
        state.update_draft(|editor| editor.title = String::from("Beta"));
        state.submit_editor();
        pump();
        assert!(
            state.notes.get_untracked().is_empty(),
            "the renamed note left the filtered list"
        );
    }

    #[test]
    fn submit_with_invalid_title_keeps_the_dialog_open() {
        let fake = FakeApi::new();
        let state = AppState::with_runner(Arc::new(fake.clone()), inline_runner());
        state.open_create();
        state.submit_editor();
        let editor = state.editor.get_untracked().expect("dialog stays open");
        assert!(editor.error.is_some());
        assert!(fake.requests().is_empty(), "no request was started");
    }

    #[test]
    fn update_reloads_the_detail_retry_counter() {
        let fake = FakeApi::new();
        fake.push_list(Ok(Page::new(vec![Note::new(1, "A", "", false)], 1, 20, 1)));
        fake.push_update(Ok(Note::new(1, "B", "", false)));
        let state = AppState::with_runner(Arc::new(fake), inline_runner());
        state.refresh();
        pump();
        state.open_edit(1);
        state.update_draft(|editor| editor.title = String::from("B"));
        state.submit_editor();
        pump();
        assert_eq!(state.notes.get_untracked()[0].title, "B");
        assert_eq!(state.detail_retry.get_untracked(), 1);
    }

    #[test]
    fn delete_removes_the_note_and_clears_the_selection() {
        let fake = FakeApi::new();
        fake.push_list(Ok(Page::new(vec![Note::new(1, "A", "", false)], 1, 20, 1)));
        fake.push_delete(Ok(()));
        let state = AppState::with_runner(Arc::new(fake), inline_runner());
        state.refresh();
        pump();
        state.select(1);
        state.request_delete();
        assert_eq!(state.confirm_delete.get_untracked(), Some(1));
        state.confirm_delete();
        pump();
        assert!(state.notes.get_untracked().is_empty());
        assert_eq!(state.selected.get_untracked(), None);
    }

    #[test]
    fn load_more_appends_the_next_page() {
        let fake = FakeApi::new();
        fake.push_list(Ok(Page::new(vec![Note::new(2, "B", "", false)], 1, 1, 2)));
        fake.push_list(Ok(Page::new(vec![Note::new(1, "A", "", false)], 2, 1, 2)));
        let state = AppState::with_runner(Arc::new(fake.clone()), inline_runner());
        state.refresh();
        pump();
        state.load_more();
        pump();
        let ids: Vec<u64> = state
            .notes
            .get_untracked()
            .iter()
            .map(|note| note.id)
            .collect();
        assert_eq!(ids, vec![2, 1]);
        assert!(!state.has_more.get_untracked());
        // A third call would be a no-op: no more pages.
        state.load_more();
        assert_eq!(fake.requests().len(), 2);
    }

    #[test]
    fn detail_resource_loads_the_selected_note() {
        let fake = FakeApi::new();
        fake.push_get(Ok(Note::new(7, "Seven", "", false)));
        let state = AppState::with_runner(Arc::new(fake), inline_runner());
        let detail = state.detail_resource();
        assert!(matches!(
            detail.state(),
            rui::reactive::ResourceState::Ready(None)
        ));
        state.select(7);
        pump();
        match detail.state() {
            rui::reactive::ResourceState::Ready(Some(Ok(note))) => assert_eq!(note.id, 7),
            other => panic!("unexpected state: {other:?}"),
        }
    }

    #[test]
    fn detail_resource_discards_stale_selections() {
        let fake = FakeApi::new();
        // The jobs run in reverse order below, so the scripts are pushed in
        // execution order: the newer selection answers first.
        fake.push_get(Ok(Note::new(2, "Two", "", false)));
        fake.push_get(Ok(Note::new(1, "One", "", false)));
        let jobs: Jobs = Rc::new(RefCell::new(Vec::new()));
        let captured = jobs.clone();
        let runner: BlockingRunner = Rc::new(move |job| captured.borrow_mut().push(job));
        let state = AppState::with_runner(Arc::new(fake), runner);
        let detail = state.detail_resource();
        state.select(1);
        pump();
        state.select(2);
        pump();
        assert_eq!(jobs.borrow().len(), 2, "one job per selection");
        // The late answer for note 1 arrives after note 2 was selected.
        let second = jobs.borrow_mut().pop().expect("second job");
        let first = jobs.borrow_mut().pop().expect("first job");
        second();
        first();
        pump();
        match detail.state() {
            rui::reactive::ResourceState::Ready(Some(Ok(note))) => assert_eq!(note.id, 2),
            other => panic!("unexpected state: {other:?}"),
        }
    }
}
