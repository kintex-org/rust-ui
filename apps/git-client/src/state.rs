//! The state of the app and everything that changes it.
//!
//! Blocking git calls run through the [`BlockingRunner`]. Their results come
//! back as messages through one [`SignalSender`](rui::reactive::SignalSender)
//! and are applied on the UI thread; generation counters drop answers that are
//! no longer wanted. Actions that change the repository run one at a time.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rui::Clipboard;
use rui::dialog::open_file_dialog;
use rui::events::TimerId;
use rui::prelude::*;
use rui::primitives::toast::{Queue, ToastData};
use rui::reactive::untrack;
use rui::traits::OpenDialogOptions;
use rui::tree::TreeHandle;

use crate::config::{Config, ConfigStore};
use crate::git::{
    Action, Backend, CancelToken, CommitDetail, CommitSummary, DiffTarget, FileChange, GitError,
    HunkMode, LogQuery, RepoPath, Repository, Snapshot,
};
use crate::ui::diff_model::DiffDoc;
use crate::worker::BlockingRunner;

/// Commits read per page.
pub(crate) const PAGE: usize = 200;
/// Quiet time before a history search starts.
pub(crate) const DEBOUNCE: Duration = Duration::from_millis(250);

/// Which view fills the window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum MainView {
    #[default]
    Changes,
    History,
}

/// Which list of the changes view.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Section {
    Staged,
    Unstaged,
}

impl Section {
    pub(crate) fn files(self, snapshot: &Snapshot) -> &[FileChange] {
        match self {
            Self::Staged => &snapshot.status.staged,
            Self::Unstaged => &snapshot.status.unstaged,
        }
    }

    fn other(self) -> Self {
        match self {
            Self::Staged => Self::Unstaged,
            Self::Unstaged => Self::Staged,
        }
    }
}

/// The selected file of the changes view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Selection {
    pub section: Section,
    pub path: RepoPath,
}

/// What a diff pane shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) enum DiffState {
    #[default]
    Empty,
    Loading,
    Ready(Arc<DiffDoc>),
    Failed(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum DetailState {
    #[default]
    Empty,
    Loading,
    Ready(Arc<CommitDetail>),
    Failed(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum ListState {
    #[default]
    Idle,
    Loading,
    Failed(String),
}

/// A failed action, shown in a dialog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ErrorReport {
    pub title: String,
    pub hint: String,
    /// What git wrote.
    pub detail: String,
}

/// A question before something that cannot be undone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Confirm {
    pub title: String,
    pub body: String,
    pub confirm: &'static str,
    pub action: Action,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Busy {
    pub name: &'static str,
    pub network: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pane {
    Changes,
    Commit,
}

type Opened = (Arc<dyn Repository>, Snapshot);

enum Message {
    Opened(u64, PathBuf, Result<Opened, GitError>),
    Snapshot(u64, Result<Snapshot, GitError>),
    Diff(Pane, u64, Result<DiffDoc, GitError>),
    Done(u64, Action, Result<(), GitError>),
    Log(u64, usize, usize, Result<Vec<CommitSummary>, GitError>),
    Detail(u64, Result<CommitDetail, GitError>),
    HeadMessage(u64, Result<String, GitError>),
}

/// Bookkeeping that no view reads.
#[derive(Default)]
struct Work {
    repository: Option<Arc<dyn Repository>>,
    /// Counts opened repositories; actions of an earlier one are ignored.
    epoch: u64,
    open: u64,
    snapshot: u64,
    diff: u64,
    commit_diff: u64,
    log: u64,
    detail: u64,
    head_message: u64,
    queue: VecDeque<Action>,
    cancel: CancelToken,
    /// The draft put aside while amending.
    draft: Option<(String, String)>,
    /// The history no longer matches the repository.
    history_stale: bool,
    debounce: Option<TimerId>,
}

fn next(counter: &mut u64) -> u64 {
    *counter += 1;
    *counter
}

/// The signals behind the views.
#[derive(Clone, Copy)]
pub(crate) struct Signals {
    /// The open repository; `None` shows the start screen.
    pub root: Signal<Option<PathBuf>>,
    pub opening: Signal<bool>,
    pub open_error: Signal<Option<String>>,
    pub view: Signal<MainView>,
    pub snapshot: Signal<Arc<Snapshot>>,
    pub status_error: Signal<Option<String>>,
    pub selection: Signal<Option<Selection>>,
    pub diff: Signal<DiffState>,
    pub hunk: Signal<usize>,
    pub subject: Signal<String>,
    pub body: Signal<String>,
    pub amend: Signal<bool>,
    pub busy: Signal<Option<Busy>>,
    pub error: Signal<Option<ErrorReport>>,
    pub confirm: Signal<Option<Confirm>>,
    pub branch_dialog: Signal<bool>,
    pub palette: Signal<bool>,
    pub sidebar: Signal<bool>,
    pub commits: Signal<Arc<Vec<Arc<CommitSummary>>>>,
    pub history: Signal<ListState>,
    pub has_more: Signal<bool>,
    pub query: Signal<String>,
    pub commit: Signal<Option<String>>,
    pub detail: Signal<DetailState>,
    pub commit_file: Signal<Option<RepoPath>>,
    pub commit_diff: Signal<DiffState>,
    /// Bumped to move the focus to the history search.
    pub focus_search: Signal<u32>,
}

/// The state of the app. Clones share it.
///
/// # Example
///
/// ```rust
/// use git_client::AppState;
/// use git_client::config::ConfigStore;
/// use git_client::git::CliGit;
/// use git_client::worker::thread_runner;
/// use std::sync::Arc;
///
/// let state = AppState::new(Arc::new(CliGit::new()), thread_runner(), ConfigStore::in_memory());
/// assert!(state.repository_root().is_none());
/// ```
#[derive(Clone)]
pub struct AppState {
    backend: Arc<dyn Backend>,
    runner: BlockingRunner,
    store: Rc<ConfigStore>,
    config: Rc<RefCell<Config>>,
    clock: Rc<Cell<Option<i64>>>,
    work: Rc<RefCell<Work>>,
    inbox: Signal<VecDeque<Message>>,
    pub(crate) ui: Signals,
    pub(crate) recent: Signal<Vec<PathBuf>>,
    pub(crate) dark: Signal<Option<bool>>,
    pub(crate) toasts: Queue,
    pub(crate) handle: Rc<RefCell<Option<TreeHandle>>>,
    pub(crate) clipboard: Rc<RefCell<Option<Rc<dyn Clipboard>>>>,
}

impl AppState {
    /// Creates the state with no repository open.
    ///
    /// # Example
    ///
    /// ```rust
    /// use git_client::AppState;
    /// use git_client::config::ConfigStore;
    /// use git_client::git::CliGit;
    /// use git_client::worker::thread_runner;
    /// use std::sync::Arc;
    ///
    /// let state = AppState::new(Arc::new(CliGit::new()), thread_runner(), ConfigStore::in_memory());
    /// assert!(state.repository_root().is_none());
    /// ```
    pub fn new(backend: Arc<dyn Backend>, runner: BlockingRunner, store: ConfigStore) -> Self {
        let config = store.load();
        let ui = Signals {
            root: signal(None),
            opening: signal(false),
            open_error: signal(None),
            view: signal(MainView::Changes),
            snapshot: signal(Arc::new(Snapshot::default())),
            status_error: signal(None),
            selection: signal(None),
            diff: signal(DiffState::Empty),
            hunk: signal(0),
            subject: signal(String::new()),
            body: signal(String::new()),
            amend: signal(false),
            busy: signal(None),
            error: signal(None),
            confirm: signal(None),
            branch_dialog: signal(false),
            palette: signal(false),
            sidebar: signal(true),
            commits: signal(Arc::new(Vec::new())),
            history: signal(ListState::Idle),
            has_more: signal(false),
            query: signal(String::new()),
            commit: signal(None),
            detail: signal(DetailState::Empty),
            commit_file: signal(None),
            commit_diff: signal(DiffState::Empty),
            focus_search: signal(0),
        };
        let state = Self {
            backend,
            runner,
            store: Rc::new(store),
            recent: signal(config.recent.clone()),
            dark: signal(config.dark),
            config: Rc::new(RefCell::new(config)),
            clock: Rc::new(Cell::new(None)),
            work: Rc::default(),
            inbox: signal(VecDeque::new()),
            ui,
            toasts: Queue::new(),
            handle: Rc::default(),
            clipboard: Rc::default(),
        };
        let receiver = state.clone();
        effect(move || {
            if receiver.inbox.with(VecDeque::is_empty) {
                return;
            }
            untrack(|| {
                let mut messages = VecDeque::new();
                receiver
                    .inbox
                    .update(|inbox| std::mem::swap(inbox, &mut messages));
                for message in messages {
                    receiver.receive(message);
                }
            });
        });
        state
    }

    /// Fixes the time that relative dates are measured from, for tests.
    ///
    /// # Example
    ///
    /// ```rust
    /// use git_client::AppState;
    /// use git_client::config::ConfigStore;
    /// use git_client::git::CliGit;
    /// use git_client::worker::thread_runner;
    /// use std::sync::Arc;
    ///
    /// let state = AppState::new(Arc::new(CliGit::new()), thread_runner(), ConfigStore::in_memory())
    ///     .with_time(1_700_000_000);
    /// assert!(state.repository_root().is_none());
    /// ```
    pub fn with_time(self, unix_seconds: i64) -> Self {
        self.clock.set(Some(unix_seconds));
        self
    }

    /// Returns the work tree of the open repository.
    ///
    /// # Example
    ///
    /// ```rust
    /// use git_client::AppState;
    /// use git_client::config::ConfigStore;
    /// use git_client::git::CliGit;
    /// use git_client::worker::thread_runner;
    /// use std::sync::Arc;
    ///
    /// let state = AppState::new(Arc::new(CliGit::new()), thread_runner(), ConfigStore::in_memory());
    /// assert_eq!(state.repository_root(), None);
    /// ```
    pub fn repository_root(&self) -> Option<PathBuf> {
        self.ui.root.get_untracked()
    }

    pub(crate) fn now(&self) -> i64 {
        self.clock.get().unwrap_or_else(|| {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |elapsed| elapsed.as_secs() as i64)
        })
    }

    /// Runs `job` on the runner and delivers its message to the UI thread.
    fn spawn(&self, job: impl FnOnce() -> Message + Send + 'static) {
        let sender = self.inbox.sender();
        (self.runner)(Box::new(move || {
            let message = job();
            sender.update(move |inbox| inbox.push_back(message));
        }));
    }

    fn repository(&self) -> Option<Arc<dyn Repository>> {
        self.work.borrow().repository.clone()
    }

    // Opening

    /// Opens the repository holding `path`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use git_client::AppState;
    /// use git_client::config::ConfigStore;
    /// use git_client::git::CliGit;
    /// use git_client::worker::BlockingRunner;
    /// use std::rc::Rc;
    /// use std::sync::Arc;
    ///
    /// // A runner that never runs keeps the doc test off the disk.
    /// let runner: BlockingRunner = Rc::new(|_job| {});
    /// let state = AppState::new(Arc::new(CliGit::new()), runner, ConfigStore::in_memory());
    /// state.open(std::path::PathBuf::from("/tmp"));
    /// ```
    pub fn open(&self, path: PathBuf) {
        let generation = next(&mut self.work.borrow_mut().open);
        self.ui.opening.set(true);
        self.ui.open_error.set(None);
        let backend = self.backend.clone();
        self.spawn(move || {
            let result = backend.open(&path).and_then(|repository| {
                let snapshot = repository.snapshot()?;
                Ok((repository, snapshot))
            });
            Message::Opened(generation, path, result)
        });
    }

    /// Asks for a folder and opens it.
    pub(crate) fn choose_folder(&self) {
        let state = self.clone();
        let options = OpenDialogOptions {
            title: String::from("Open repository"),
            select_directories: true,
            ..OpenDialogOptions::default()
        };
        open_file_dialog(
            options,
            Box::new(move |result| match result {
                Ok(Some(paths)) => {
                    if let Some(path) = paths.into_iter().next() {
                        state.open(path);
                    }
                }
                Ok(None) => {}
                Err(error) => state.ui.error.set(Some(ErrorReport {
                    title: String::from("Could not show the folder dialog"),
                    hint: String::from("Drop a folder on the window instead."),
                    detail: error.to_string(),
                })),
            }),
        );
    }

    fn opened(&self, path: PathBuf, result: Result<Opened, GitError>) {
        self.ui.opening.set(false);
        let (repository, snapshot) = match result {
            Ok(opened) => opened,
            Err(error) => {
                let message = format!("{}: {}", path.display(), error.stderr());
                if self.ui.root.get_untracked().is_some() {
                    self.ui.error.set(Some(ErrorReport {
                        title: String::from("Could not open the folder"),
                        hint: String::from("The open repository is unchanged."),
                        detail: message,
                    }));
                } else {
                    self.ui.open_error.set(Some(message));
                }
                return;
            }
        };
        let root = repository.root().to_path_buf();
        {
            let mut work = self.work.borrow_mut();
            work.repository = Some(repository);
            work.epoch += 1;
            // Answers still on their way belong to the previous repository.
            work.snapshot += 1;
            work.diff += 1;
            work.commit_diff += 1;
            work.log += 1;
            work.detail += 1;
            work.head_message += 1;
            work.queue.clear();
            work.cancel.cancel();
            work.draft = None;
            work.history_stale = true;
        }
        self.config.borrow_mut().remember(&root);
        self.save_config();
        self.recent.set(self.config.borrow().recent.clone());
        batch(|| {
            self.ui.busy.set(None);
            self.ui.view.set(MainView::Changes);
            self.ui.status_error.set(None);
            self.ui.selection.set(None);
            self.ui.diff.set(DiffState::Empty);
            self.ui.subject.set(String::new());
            self.ui.body.set(String::new());
            self.ui.amend.set(false);
            self.ui.confirm.set(None);
            self.ui.query.set(String::new());
            self.ui.commits.set(Arc::new(Vec::new()));
            self.ui.history.set(ListState::Idle);
            self.ui.has_more.set(false);
            self.ui.commit.set(None);
            self.ui.detail.set(DetailState::Empty);
            self.ui.commit_file.set(None);
            self.ui.commit_diff.set(DiffState::Empty);
            self.ui.snapshot.set(Arc::new(Snapshot::default()));
            self.ui.root.set(Some(root));
        });
        self.apply_snapshot(snapshot);
    }

    fn save_config(&self) {
        if let Err(error) = self.store.save(&self.config.borrow()) {
            eprintln!("git-client: the settings were not saved: {error}");
        }
    }

    // Status, selection and diff

    /// Reads the status again.
    ///
    /// # Example
    ///
    /// ```rust
    /// use git_client::AppState;
    /// use git_client::config::ConfigStore;
    /// use git_client::git::CliGit;
    /// use git_client::worker::thread_runner;
    /// use std::sync::Arc;
    ///
    /// let state = AppState::new(Arc::new(CliGit::new()), thread_runner(), ConfigStore::in_memory());
    /// state.refresh(); // nothing is open, so nothing happens
    /// ```
    pub fn refresh(&self) {
        let Some(repository) = self.repository() else {
            return;
        };
        let generation = next(&mut self.work.borrow_mut().snapshot);
        self.spawn(move || Message::Snapshot(generation, repository.snapshot()));
    }

    /// Reads the status when the window got the focus back.
    pub(crate) fn refresh_on_focus(&self) {
        if self.ui.busy.get_untracked().is_none() && !self.ui.opening.get_untracked() {
            self.refresh();
        }
    }

    fn apply_snapshot(&self, snapshot: Snapshot) {
        let previous = self.ui.snapshot.get_untracked();
        let history_changed = previous.status.head.oid != snapshot.status.head.oid
            || previous.branches != snapshot.branches;
        let selection = self.follow_selection(&previous, &snapshot);
        let snapshot = Arc::new(snapshot);
        batch(|| {
            self.ui.status_error.set(None);
            if *previous != *snapshot {
                self.ui.snapshot.set(snapshot);
            }
        });
        if self.ui.selection.get_untracked() != selection {
            self.ui.selection.set(selection);
            self.ui.hunk.set(0);
            self.ui.diff.set(DiffState::Empty);
        }
        // The content may have changed even when the list did not.
        self.load_diff();
        if history_changed {
            self.work.borrow_mut().history_stale = true;
        }
        if self.ui.view.get_untracked() == MainView::History {
            self.ensure_history();
        }
    }

    /// Keeps the selected file, or moves to its neighbor when it left the list.
    fn follow_selection(&self, old: &Snapshot, new: &Snapshot) -> Option<Selection> {
        let pick = |section: Section, index: usize| {
            let files = section.files(new);
            files
                .get(index.min(files.len().saturating_sub(1)))
                .map(|file| Selection {
                    section,
                    path: file.path.clone(),
                })
        };
        let Some(selection) = self.ui.selection.get_untracked() else {
            return pick(Section::Unstaged, 0).or_else(|| pick(Section::Staged, 0));
        };
        let has = |section: Section| {
            section
                .files(new)
                .iter()
                .any(|file| file.path == selection.path)
        };
        if has(selection.section) {
            return Some(selection);
        }
        let index = selection
            .section
            .files(old)
            .iter()
            .position(|file| file.path == selection.path)
            .unwrap_or(0);
        if let Some(neighbor) = pick(selection.section, index) {
            return Some(neighbor);
        }
        let other = selection.section.other();
        if has(other) {
            return Some(Selection {
                section: other,
                path: selection.path,
            });
        }
        pick(other, 0)
    }

    pub(crate) fn select(&self, section: Section, path: RepoPath) {
        let selection = Some(Selection { section, path });
        if self.ui.selection.get_untracked() == selection {
            return;
        }
        batch(|| {
            self.ui.selection.set(selection);
            self.ui.hunk.set(0);
            self.ui.diff.set(DiffState::Empty);
        });
        self.load_diff();
    }

    /// The selected file as the status lists it.
    pub(crate) fn selected_file(&self) -> Option<(Section, FileChange)> {
        let selection = self.ui.selection.get_untracked()?;
        let snapshot = self.ui.snapshot.get_untracked();
        selection
            .section
            .files(&snapshot)
            .iter()
            .find(|file| file.path == selection.path)
            .map(|file| (selection.section, file.clone()))
    }

    fn load_diff(&self) {
        let (Some(repository), Some((section, file))) = (self.repository(), self.selected_file())
        else {
            next(&mut self.work.borrow_mut().diff);
            self.ui.diff.set(DiffState::Empty);
            return;
        };
        let target = match section {
            Section::Staged => DiffTarget::Staged(file),
            Section::Unstaged => DiffTarget::Unstaged(file),
        };
        if self.ui.diff.get_untracked() == DiffState::Empty {
            self.ui.diff.set(DiffState::Loading);
        }
        let generation = next(&mut self.work.borrow_mut().diff);
        self.request_diff(Pane::Changes, generation, repository, target);
    }

    fn request_diff(
        &self,
        pane: Pane,
        generation: u64,
        repository: Arc<dyn Repository>,
        target: DiffTarget,
    ) {
        self.spawn(move || {
            let result = repository
                .diff(&target)
                .map(|diff| DiffDoc::build(target, diff));
            Message::Diff(pane, generation, result)
        });
    }

    fn apply_diff(&self, pane: Pane, result: Result<DiffDoc, GitError>) {
        let slot = match pane {
            Pane::Changes => self.ui.diff,
            Pane::Commit => self.ui.commit_diff,
        };
        let state = match result {
            Ok(doc) => DiffState::Ready(Arc::new(doc)),
            Err(error) => DiffState::Failed(error.stderr()),
        };
        // An unchanged diff keeps its view and scroll position.
        if slot.get_untracked() != state {
            if let (Pane::Changes, DiffState::Ready(doc)) = (pane, &state) {
                let last = doc.hunk_rows.len().saturating_sub(1);
                if self.ui.hunk.get_untracked() > last {
                    self.ui.hunk.set(last);
                }
            }
            slot.set(state);
        }
    }

    // Actions

    /// Queues an action; actions run one after another.
    pub(crate) fn perform(&self, action: Action) {
        if self.repository().is_none() {
            return;
        }
        self.work.borrow_mut().queue.push_back(action);
        self.pump();
    }

    fn pump(&self) {
        if self.ui.busy.get_untracked().is_some() {
            return;
        }
        let Some(repository) = self.repository() else {
            return;
        };
        let (action, epoch, cancel) = {
            let mut work = self.work.borrow_mut();
            let Some(action) = work.queue.pop_front() else {
                return;
            };
            work.cancel = CancelToken::new();
            (action, work.epoch, work.cancel.clone())
        };
        self.ui.busy.set(Some(Busy {
            name: action.name(),
            network: action.is_network(),
        }));
        self.spawn(move || {
            let result = repository.run(&action, &cancel);
            Message::Done(epoch, action, result)
        });
    }

    /// Stops the running network action.
    pub(crate) fn cancel(&self) {
        self.work.borrow().cancel.cancel();
    }

    fn done(&self, action: Action, result: Result<(), GitError>) {
        self.ui.busy.set(None);
        match result {
            Ok(()) => self.succeeded(&action),
            Err(GitError::Cancelled) => {
                self.toasts
                    .push(ToastData::info(format!("{} cancelled", action.name())));
            }
            Err(error) => self.failed(action, &error),
        }
        self.refresh();
        self.pump();
    }

    fn succeeded(&self, action: &Action) {
        let branch = self.ui.snapshot.get_untracked().status.head.name();
        let message = match action {
            Action::Commit { amend, .. } => {
                batch(|| {
                    self.ui.subject.set(String::new());
                    self.ui.body.set(String::new());
                    self.ui.amend.set(false);
                });
                self.work.borrow_mut().draft = None;
                if *amend {
                    String::from("Amended the last commit")
                } else {
                    format!("Committed to {branch}")
                }
            }
            Action::Switch(name) => format!("Switched to {name}"),
            Action::Track(name) => format!("Switched to a new branch tracking {name}"),
            Action::CreateBranch { name, .. } => format!("Created {name}"),
            Action::DeleteBranch { name, .. } => format!("Deleted {name}"),
            Action::Fetch => String::from("Fetched all remotes"),
            Action::Pull => format!("Pulled {branch}"),
            Action::Push => format!("Pushed {branch}"),
            _ => return,
        };
        self.toasts.push(ToastData::success(message));
    }

    fn failed(&self, action: Action, error: &GitError) {
        let detail = error.stderr();
        if let Action::DeleteBranch { name, force: false } = &action
            && detail.contains("not fully merged")
        {
            self.ui.confirm.set(Some(Confirm {
                title: format!("Delete the unmerged branch {name}?"),
                body: String::from(
                    "Its commits are not on any other branch you have checked out. \
                     Deleting it can lose them.",
                ),
                confirm: "Delete anyway",
                action: Action::DeleteBranch {
                    name: name.clone(),
                    force: true,
                },
            }));
            return;
        }
        // Later steps were queued on the assumption that this one worked.
        self.work.borrow_mut().queue.clear();
        self.ui.error.set(Some(ErrorReport {
            title: format!("{} failed", action.name()),
            hint: String::from(hint(&detail)),
            detail,
        }));
    }

    pub(crate) fn stage(&self, file: &FileChange) {
        self.perform(Action::Stage(file.paths().cloned().collect()));
    }

    pub(crate) fn unstage(&self, file: &FileChange) {
        self.perform(Action::Unstage(file.paths().cloned().collect()));
    }

    /// Stages or unstages the selected file.
    pub(crate) fn toggle_selected(&self) {
        match self.selected_file() {
            Some((Section::Unstaged, file)) => self.stage(&file),
            Some((Section::Staged, file)) => self.unstage(&file),
            None => {}
        }
    }

    pub(crate) fn ask_discard(&self, files: Vec<FileChange>) {
        use crate::git::ChangeKind;

        let files: Vec<FileChange> = files
            .into_iter()
            .filter(|file| file.kind != ChangeKind::Conflicted)
            .collect();
        let (title, body, confirm) = match files.as_slice() {
            [] => return,
            [file] if file.kind == ChangeKind::Untracked => (
                format!("Delete {}?", file.path.name()),
                format!(
                    "{} is not tracked by git. Deleting it cannot be undone.",
                    file.path.display()
                ),
                "Delete file",
            ),
            [file] => (
                format!("Discard changes in {}?", file.path.name()),
                format!(
                    "The unstaged changes in {} will be lost. This cannot be undone.",
                    file.path.display()
                ),
                "Discard changes",
            ),
            many => {
                let untracked = many
                    .iter()
                    .filter(|file| file.kind == ChangeKind::Untracked)
                    .count();
                let mut body =
                    format!("The unstaged changes in {} files will be lost.", many.len());
                if untracked > 0 {
                    body.push_str(&format!(" {untracked} untracked files will be deleted."));
                }
                body.push_str(" This cannot be undone.");
                (String::from("Discard all changes?"), body, "Discard all")
            }
        };
        self.ui.confirm.set(Some(Confirm {
            title,
            body,
            confirm,
            action: Action::Discard(files),
        }));
    }

    /// Stages, unstages or asks to discard one hunk of the shown diff.
    pub(crate) fn hunk_action(&self, hunk: usize, mode: HunkMode) {
        if self.ui.busy.get_untracked().is_some() {
            return;
        }
        let DiffState::Ready(doc) = self.ui.diff.get_untracked() else {
            return;
        };
        let fits = match doc.target {
            DiffTarget::Staged(_) => mode == HunkMode::Unstage,
            DiffTarget::Unstaged(_) => mode != HunkMode::Unstage,
            DiffTarget::Commit { .. } => false,
        };
        let Some(patch) = doc.diff.hunk_patch(hunk).filter(|_| fits) else {
            return;
        };
        let action = Action::ApplyHunk { patch, mode };
        if mode == HunkMode::Discard {
            self.ui.confirm.set(Some(Confirm {
                title: String::from("Discard this hunk?"),
                body: format!(
                    "These lines of {} will be lost. This cannot be undone.",
                    doc.target.file().path.display()
                ),
                confirm: "Discard hunk",
                action,
            }));
        } else {
            self.perform(action);
        }
    }

    // Commit

    pub(crate) fn can_commit(&self) -> bool {
        let snapshot = self.ui.snapshot.get();
        self.ui.busy.get().is_none()
            && !self.ui.subject.with(|subject| subject.trim().is_empty())
            && (self.ui.amend.get() || snapshot.merging || !snapshot.status.staged.is_empty())
    }

    pub(crate) fn commit(&self) {
        if !untrack(|| self.can_commit()) {
            return;
        }
        let mut message = self.ui.subject.get_untracked().trim().to_string();
        let body = self.ui.body.get_untracked();
        if !body.trim().is_empty() {
            message.push_str("\n\n");
            message.push_str(body.trim_end());
        }
        message.push('\n');
        let amend = self.ui.amend.get_untracked();
        self.perform(Action::Commit { message, amend });
    }

    /// Switches amending on, which shows the last message, or off, which
    /// brings the draft back.
    pub(crate) fn set_amend(&self, amend: bool) {
        if self.ui.amend.get_untracked() == amend {
            return;
        }
        self.ui.amend.set(amend);
        if amend {
            let Some(repository) = self.repository() else {
                return;
            };
            let generation = {
                let mut work = self.work.borrow_mut();
                work.draft = Some((
                    self.ui.subject.get_untracked(),
                    self.ui.body.get_untracked(),
                ));
                next(&mut work.head_message)
            };
            self.spawn(move || Message::HeadMessage(generation, repository.head_message()));
        } else {
            let draft = {
                let mut work = self.work.borrow_mut();
                next(&mut work.head_message);
                work.draft.take()
            };
            let (subject, body) = draft.unwrap_or_default();
            batch(|| {
                self.ui.subject.set(subject);
                self.ui.body.set(body);
            });
        }
    }

    // Branches

    pub(crate) fn switch_to(&self, name: &str) {
        let snapshot = self.ui.snapshot.get_untracked();
        let Some(branch) = snapshot.branches.iter().find(|branch| branch.name == name) else {
            return;
        };
        if branch.current {
            return;
        }
        if !branch.remote {
            self.perform(Action::Switch(branch.name.clone()));
            return;
        }
        let local = snapshot
            .remotes
            .iter()
            .find_map(|remote| branch.name.strip_prefix(remote)?.strip_prefix('/'))
            .unwrap_or(&branch.name);
        let existing = snapshot
            .branches
            .iter()
            .find(|other| !other.remote && other.name == local);
        match existing {
            Some(other) if other.current => {}
            Some(other) => self.perform(Action::Switch(other.name.clone())),
            None => self.perform(Action::Track(branch.name.clone())),
        }
    }

    pub(crate) fn ask_delete_branch(&self, name: &str) {
        let snapshot = self.ui.snapshot.get_untracked();
        let deletable = snapshot
            .branches
            .iter()
            .any(|branch| branch.name == name && !branch.remote && !branch.current);
        if deletable {
            self.ui.confirm.set(Some(Confirm {
                title: format!("Delete branch {name}?"),
                body: String::from("The branch is removed. Its merged commits stay."),
                confirm: "Delete branch",
                action: Action::DeleteBranch {
                    name: name.to_string(),
                    force: false,
                },
            }));
        }
    }

    // History

    pub(crate) fn show(&self, view: MainView) {
        self.ui.view.set(view);
        if view == MainView::History {
            self.ensure_history();
        }
    }

    fn ensure_history(&self) {
        if std::mem::take(&mut self.work.borrow_mut().history_stale) {
            let loaded = self.ui.commits.with_untracked(|commits| commits.len());
            self.load_history(0, loaded.max(PAGE));
        }
    }

    fn load_history(&self, skip: usize, limit: usize) {
        let Some(repository) = self.repository() else {
            return;
        };
        let generation = next(&mut self.work.borrow_mut().log);
        self.ui.history.set(ListState::Loading);
        let query = LogQuery {
            skip,
            limit,
            search: self.ui.query.get_untracked(),
        };
        self.spawn(move || Message::Log(generation, skip, limit, repository.log(&query)));
    }

    /// Reads the next page when the end of the list is near.
    pub(crate) fn load_more(&self) {
        if self.ui.has_more.get_untracked() && self.ui.history.get_untracked() == ListState::Idle {
            let loaded = self.ui.commits.with_untracked(|commits| commits.len());
            self.load_history(loaded, PAGE);
        }
    }

    /// Takes the typed search and runs it after a short pause.
    pub(crate) fn search(&self, text: String) {
        if self.ui.query.get_untracked() == text {
            return;
        }
        self.ui.query.set(text);
        // Answers of the previous text must not arrive over the new one.
        next(&mut self.work.borrow_mut().log);
        self.ui.history.set(ListState::Loading);
        let Some(handle) = self.handle.borrow().clone() else {
            self.load_history(0, PAGE);
            return;
        };
        if let Some(timer) = self.work.borrow_mut().debounce.take() {
            handle.cancel_timer(timer);
        }
        let state = self.clone();
        let timer = handle.schedule_at(handle.now() + DEBOUNCE, move || {
            state.work.borrow_mut().debounce = None;
            state.load_history(0, PAGE);
        });
        self.work.borrow_mut().debounce = Some(timer);
    }

    fn apply_log(&self, skip: usize, limit: usize, result: Result<Vec<CommitSummary>, GitError>) {
        match result {
            Ok(page) => {
                let has_more = page.len() >= limit;
                let mut commits: Vec<Arc<CommitSummary>> = if skip == 0 {
                    Vec::with_capacity(page.len())
                } else {
                    self.ui
                        .commits
                        .with_untracked(|commits| commits.as_ref().clone())
                };
                commits.extend(page.into_iter().map(Arc::new));
                let selected = self.ui.commit.get_untracked();
                let keep = selected
                    .as_ref()
                    .is_some_and(|id| commits.iter().any(|commit| &commit.id == id));
                let first = commits.first().map(|commit| commit.id.clone());
                batch(|| {
                    self.ui.commits.set(Arc::new(commits));
                    self.ui.has_more.set(has_more);
                    self.ui.history.set(ListState::Idle);
                });
                if !keep {
                    match first {
                        Some(id) => self.select_commit(id),
                        None => self.clear_commit(),
                    }
                }
            }
            Err(error) => self.ui.history.set(ListState::Failed(error.stderr())),
        }
    }

    fn clear_commit(&self) {
        let mut work = self.work.borrow_mut();
        next(&mut work.detail);
        next(&mut work.commit_diff);
        drop(work);
        batch(|| {
            self.ui.commit.set(None);
            self.ui.detail.set(DetailState::Empty);
            self.ui.commit_file.set(None);
            self.ui.commit_diff.set(DiffState::Empty);
        });
    }

    pub(crate) fn select_commit(&self, id: String) {
        if self.ui.commit.get_untracked().as_ref() == Some(&id) {
            return;
        }
        let Some(repository) = self.repository() else {
            return;
        };
        self.clear_commit();
        let generation = next(&mut self.work.borrow_mut().detail);
        batch(|| {
            self.ui.commit.set(Some(id.clone()));
            self.ui.detail.set(DetailState::Loading);
        });
        self.spawn(move || Message::Detail(generation, repository.commit_detail(&id)));
    }

    pub(crate) fn select_commit_file(&self, file: FileChange) {
        let (Some(repository), Some(id)) = (self.repository(), self.ui.commit.get_untracked())
        else {
            return;
        };
        if self.ui.commit_file.get_untracked().as_ref() == Some(&file.path) {
            return;
        }
        batch(|| {
            self.ui.commit_file.set(Some(file.path.clone()));
            self.ui.commit_diff.set(DiffState::Loading);
        });
        let generation = next(&mut self.work.borrow_mut().commit_diff);
        self.request_diff(
            Pane::Commit,
            generation,
            repository,
            DiffTarget::Commit { id, file },
        );
    }

    // Window

    pub(crate) fn toggle_theme(&self) {
        let Some(handle) = self.handle.borrow().clone() else {
            return;
        };
        let dark = handle.color_scheme().get_untracked() != rui::tree::ColorScheme::Dark;
        self.dark.set(Some(dark));
        self.config.borrow_mut().dark = Some(dark);
        self.save_config();
    }

    pub(crate) fn copy(&self, text: &str) {
        if let Some(clipboard) = self.clipboard.borrow().as_ref() {
            clipboard.write(text);
            self.toasts.push(ToastData::success("Copied"));
        }
    }

    /// Runs a command of the menu, the palette or a shortcut.
    ///
    /// Unknown ids do nothing. The ids are `open`, `refresh`, `changes`,
    /// `history`, `search`, `sidebar`, `theme`, `palette`, `commit`,
    /// `stage-all`, `unstage-all`, `discard-all`, `new-branch`, `fetch`,
    /// `pull` and `push`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use git_client::AppState;
    /// use git_client::config::ConfigStore;
    /// use git_client::git::CliGit;
    /// use git_client::worker::thread_runner;
    /// use std::sync::Arc;
    ///
    /// let state = AppState::new(Arc::new(CliGit::new()), thread_runner(), ConfigStore::in_memory());
    /// state.command("fetch"); // nothing is open, so nothing happens
    /// ```
    pub fn command(&self, id: &str) {
        match id {
            "open" => return self.choose_folder(),
            "theme" => return self.toggle_theme(),
            _ => {}
        }
        if self.ui.root.get_untracked().is_none() {
            return;
        }
        match id {
            "refresh" => self.refresh(),
            "changes" => self.show(MainView::Changes),
            "history" => self.show(MainView::History),
            "search" => {
                self.show(MainView::History);
                self.ui.focus_search.update(|count| *count += 1);
            }
            "sidebar" => self.ui.sidebar.update(|open| *open = !*open),
            "palette" => self.ui.palette.update(|open| *open = !*open),
            "commit" => self.commit(),
            "stage-all" => {
                if !self.ui.snapshot.get_untracked().status.unstaged.is_empty() {
                    self.perform(Action::StageAll);
                }
            }
            "unstage-all" => {
                if !self.ui.snapshot.get_untracked().status.staged.is_empty() {
                    self.perform(Action::UnstageAll);
                }
            }
            "discard-all" => {
                let files = self.ui.snapshot.get_untracked().status.unstaged.clone();
                self.ask_discard(files);
            }
            "new-branch" => self.ui.branch_dialog.set(true),
            "fetch" => self.perform(Action::Fetch),
            "pull" => self.perform(Action::Pull),
            "push" => self.perform(Action::Push),
            _ => {}
        }
    }

    fn receive(&self, message: Message) {
        match message {
            Message::Opened(generation, path, result) => {
                if generation == self.work.borrow().open {
                    self.opened(path, result);
                }
            }
            Message::Snapshot(generation, result) => {
                if generation == self.work.borrow().snapshot {
                    match result {
                        Ok(snapshot) => self.apply_snapshot(snapshot),
                        Err(error) => self.ui.status_error.set(Some(error.stderr())),
                    }
                }
            }
            Message::Diff(pane, generation, result) => {
                let current = {
                    let work = self.work.borrow();
                    match pane {
                        Pane::Changes => work.diff,
                        Pane::Commit => work.commit_diff,
                    }
                };
                if generation == current {
                    self.apply_diff(pane, result);
                }
            }
            Message::Done(epoch, action, result) => {
                if epoch == self.work.borrow().epoch {
                    self.done(action, result);
                }
            }
            Message::Log(generation, skip, limit, result) => {
                if generation == self.work.borrow().log {
                    self.apply_log(skip, limit, result);
                }
            }
            Message::Detail(generation, result) => {
                if generation != self.work.borrow().detail {
                    return;
                }
                match result {
                    Ok(detail) => {
                        let first = detail.files.first().cloned();
                        self.ui.detail.set(DetailState::Ready(Arc::new(detail)));
                        if let Some(file) = first {
                            self.select_commit_file(file);
                        }
                    }
                    Err(error) => self.ui.detail.set(DetailState::Failed(error.stderr())),
                }
            }
            Message::HeadMessage(generation, result) => {
                if generation != self.work.borrow().head_message {
                    return;
                }
                match result {
                    Ok(message) => {
                        let (subject, body) = message.split_once('\n').unwrap_or((&message, ""));
                        batch(|| {
                            self.ui.subject.set(subject.to_string());
                            self.ui.body.set(body.trim_start_matches('\n').to_string());
                        });
                    }
                    Err(error) => {
                        self.set_amend(false);
                        self.ui.error.set(Some(ErrorReport {
                            title: String::from("Nothing to amend"),
                            hint: String::from("The last commit could not be read."),
                            detail: error.stderr(),
                        }));
                    }
                }
            }
        }
    }
}

/// What to do about a message of git.
fn hint(stderr: &str) -> &'static str {
    let has = |needle: &str| stderr.contains(needle);
    if has("terminal prompts disabled")
        || has("Authentication failed")
        || has("could not read Username")
        || has("Permission denied (publickey")
        || has("Host key verification failed")
    {
        "Git could not sign in. This app never asks for passwords: set up a credential helper \
         or an SSH agent, then try again."
    } else if has("[rejected]") {
        "The remote has commits you do not have. Pull first, then push again."
    } else if has("fast-forward") || has("divergent branches") {
        "Your branch and its upstream have diverged. Merge or rebase in a terminal, then \
         continue here."
    } else if has("would be overwritten") {
        "Commit or discard your local changes first."
    } else if has("index.lock") {
        "Another git process is using this repository. Wait for it to finish, then try again."
    } else if has("patch does not apply") {
        "The file changed after this diff was read. The diff has been loaded again."
    } else if has("tell me who you are") || has("empty ident") {
        "Set user.name and user.email in your git configuration."
    } else if has("no tracking information") {
        "This branch has no upstream yet. Push it first."
    } else {
        "Git reported the problem below."
    }
}
