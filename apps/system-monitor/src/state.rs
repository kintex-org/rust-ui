//! What the window shows and what the user can do with it.
//!
//! [`AppState`] holds the signals. It learns about the machine through
//! [`AppState::apply`] and asks for work through the command function it was
//! built with, so tests drive it without threads or processes.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

use rui::prelude::*;
use rui::reactive::{Memo, untrack};

use crate::Action;
use crate::history::{History, Point};
use crate::rows::{self, Column, Row, Sort};
use crate::sample::{Memory, Process, ProcessKey, Reading, SignalError, Termination};
use crate::worker::{Command, Update};

/// The interval the app starts with.
pub const DEFAULT_INTERVAL: Duration = Duration::from_secs(2);

/// The intervals the user can pick, in seconds.
pub(crate) const INTERVALS: [u64; 4] = [1, 2, 5, 10];

/// The values of the newest reading, without the processes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Summary {
    pub cpu: Option<f32>,
    pub memory: Memory,
    pub load: Option<[f64; 3]>,
    pub cores: u32,
    /// Seconds since the Unix epoch.
    pub now: u64,
    pub booted: Option<u64>,
    pub count: usize,
}

/// The process the details panel describes.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Selected {
    /// The last reading of it.
    pub process: Rc<Process>,
    /// It is gone from the newest reading.
    pub exited: bool,
}

/// A signal that waits for the user's confirmation.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PendingEnd {
    pub key: ProcessKey,
    pub name: String,
    pub how: Termination,
    /// The target is this monitor.
    pub is_self: bool,
}

/// A message about something the user asked for.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Notice {
    pub failed: bool,
    pub title: String,
    pub detail: String,
}

/// A keyboard step through the rows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Move {
    Up,
    Down,
    First,
    Last,
    PageUp(usize),
    PageDown(usize),
}

/// The state of the whole window.
///
/// Cloning is cheap; clones share the same signals.
///
/// # Example
///
/// ```rust
/// use system_monitor::AppState;
/// use system_monitor::worker::Update;
///
/// let state = AppState::new(|command| println!("{command:?}"));
/// state.apply(Update::Failed(String::from("ps is missing")));
/// ```
#[derive(Clone)]
pub struct AppState {
    commands: Rc<dyn Fn(Command)>,
    /// Updates from the sampling thread that wait for the UI thread.
    inbox: Signal<Vec<Update>>,
    pub(crate) summary: Signal<Option<Summary>>,
    pub(crate) processes: Signal<Vec<Rc<Process>>>,
    pub(crate) history: Signal<History>,
    pub(crate) error: Signal<Option<String>>,
    pub(crate) query: Signal<String>,
    pub(crate) sort: Signal<Sort>,
    pub(crate) tree: Signal<bool>,
    pub(crate) collapsed: Signal<HashSet<ProcessKey>>,
    pub(crate) rows: Memo<Vec<Row>>,
    pub(crate) selected: Signal<Option<Selected>>,
    pub(crate) details_open: Signal<bool>,
    /// The command line last answered, and for which process.
    pub(crate) command_line: Signal<Option<(ProcessKey, Option<String>)>>,
    pub(crate) pending: Signal<Option<PendingEnd>>,
    pub(crate) confirm_open: Signal<bool>,
    /// Signals on their way, with the names to report them by.
    in_flight: Signal<HashMap<ProcessKey, String>>,
    pub(crate) notices: Signal<Vec<Notice>>,
    pub(crate) interval: Signal<Duration>,
    pub(crate) paused: Signal<bool>,
    pub(crate) shortcuts_open: Signal<bool>,
    pub(crate) history_open: Signal<bool>,
    /// Counts the requests to move to the search field.
    pub(crate) search_requests: Signal<u32>,
}

impl AppState {
    /// An empty state that sends its requests to `commands`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use system_monitor::AppState;
    ///
    /// let state = AppState::new(|_command| {});
    /// let copy = state.clone();
    /// # let _ = copy;
    /// ```
    pub fn new(commands: impl Fn(Command) + 'static) -> Self {
        let processes: Signal<Vec<Rc<Process>>> = signal(Vec::new());
        let query = signal(String::new());
        let sort = signal(Sort::default());
        let tree = signal(false);
        let collapsed: Signal<HashSet<ProcessKey>> = signal(HashSet::new());
        let rows = memo(move || {
            let (query, sort, tree) = (query.get(), sort.get(), tree.get());
            processes.with(|processes| {
                collapsed.with(|collapsed| rows::build(processes, &query, sort, tree, collapsed))
            })
        });
        Self {
            commands: Rc::new(commands),
            inbox: signal(Vec::new()),
            summary: signal(None),
            processes,
            history: signal(History::default()),
            error: signal(None),
            query,
            sort,
            tree,
            collapsed,
            rows,
            selected: signal(None),
            details_open: signal(true),
            command_line: signal(None),
            pending: signal(None),
            confirm_open: signal(false),
            in_flight: signal(HashMap::new()),
            notices: signal(Vec::new()),
            interval: signal(DEFAULT_INTERVAL),
            paused: signal(false),
            shortcuts_open: signal(false),
            history_open: signal(false),
            search_requests: signal(0),
        }
    }

    /// A function another thread can call with updates. They are applied on the
    /// UI thread while the view of [`crate::app_view`] is mounted.
    ///
    /// # Example
    ///
    /// ```rust
    /// use system_monitor::AppState;
    /// use system_monitor::worker::Update;
    ///
    /// let state = AppState::new(|_| {});
    /// let mut deliver = state.sink();
    /// std::thread::spawn(move || deliver(Update::Failed(String::from("no data"))))
    ///     .join()
    ///     .ok();
    /// ```
    pub fn sink(&self) -> impl FnMut(Update) + Send + 'static {
        let sender = self.inbox.sender();
        move |update| sender.update(move |inbox| inbox.push(update))
    }

    /// Applies everything [`AppState::sink`] received. Tracks the inbox, so an
    /// effect that calls it runs again for every delivery.
    pub(crate) fn drain(&self) {
        if self.inbox.with(Vec::is_empty) {
            return;
        }
        untrack(|| {
            let mut updates = Vec::new();
            self.inbox.update(|inbox| updates = std::mem::take(inbox));
            for update in updates {
                self.apply(update);
            }
        });
    }

    /// Takes in one update of the sampling thread.
    ///
    /// # Example
    ///
    /// ```rust
    /// use system_monitor::AppState;
    /// use system_monitor::sample::Reading;
    /// use system_monitor::worker::Update;
    ///
    /// let state = AppState::new(|_| {});
    /// state.apply(Update::Reading(Box::new(Reading::default())));
    /// ```
    pub fn apply(&self, update: Update) {
        batch(|| match update {
            Update::Reading(reading) => self.apply_reading(*reading),
            Update::Failed(message) => self.error.set(Some(message)),
            Update::CommandLine(key, line) => self.command_line.set(Some((key, line))),
            Update::Ended { key, how, result } => self.ended(key, how, result),
        });
    }

    fn apply_reading(&self, reading: Reading) {
        let previous = self
            .history
            .with_untracked(|history| history.latest().map(|point| point.at));
        // A sleeping computer leaves a hole the chart must not bridge.
        let longest = self.interval.get_untracked() * 3 + Duration::from_secs(2);
        let gap = reading.gap
            || previous.is_some_and(|previous| reading.at.saturating_sub(previous) > longest);
        let point = Point {
            at: reading.at,
            cpu: reading.cpu,
            memory: reading.memory.used,
            load: reading.load.map(|load| load[0]),
            gap,
        };
        self.history.update(|history| history.push(point));
        self.summary.set(Some(Summary {
            cpu: reading.cpu,
            memory: reading.memory,
            load: reading.load,
            cores: reading.cores,
            now: reading.now,
            booted: reading.booted,
            count: reading.processes.len(),
        }));
        let processes: Vec<Rc<Process>> = reading.processes.into_iter().map(Rc::new).collect();
        if let Some(selected) = self.selected.get_untracked() {
            let key = selected.process.info.key;
            let next = match processes.iter().find(|process| process.info.key == key) {
                Some(process) => Selected {
                    process: Rc::clone(process),
                    exited: false,
                },
                None => Selected {
                    exited: true,
                    ..selected.clone()
                },
            };
            if next != selected {
                self.selected.set(Some(next));
            }
        }
        self.processes.set(processes);
        if self.error.with_untracked(Option::is_some) {
            self.error.set(None);
        }
    }

    /// Does what a shortcut or a menu entry asks for. Nothing happens while a
    /// dialog waits for an answer.
    ///
    /// # Example
    ///
    /// ```rust
    /// use system_monitor::{Action, AppState};
    ///
    /// let state = AppState::new(|command| println!("{command:?}"));
    /// state.perform(Action::Pause);
    /// ```
    pub fn perform(&self, action: Action) {
        let modal = self.confirm_open.get_untracked()
            || self.shortcuts_open.get_untracked()
            || self.history_open.get_untracked();
        if modal {
            return;
        }
        match action {
            Action::Search => self.search_requests.update(|count| *count += 1),
            Action::Pause => self.toggle_pause(),
            Action::Refresh => self.refresh(),
            Action::Tree => self.toggle_tree(),
            Action::Details => self.toggle_details(),
            Action::Quit => self.request_end(Termination::Quit),
            Action::ForceQuit => self.request_end(Termination::Force),
            Action::SortCpu => self.sort_by(Column::Cpu),
            Action::SortMemory => self.sort_by(Column::Memory),
            Action::SortName => self.sort_by(Column::Name),
            Action::SortPid => self.sort_by(Column::Pid),
            Action::Help => self.shortcuts_open.set(true),
        }
    }

    /// The key of the selected process. Tracked.
    pub(crate) fn selected_key(&self) -> Option<ProcessKey> {
        self.selected
            .with(|selected| selected.as_ref().map(|selected| selected.process.info.key))
    }

    fn selected_key_now(&self) -> Option<ProcessKey> {
        untrack(|| self.selected_key())
    }

    /// Selects a process of the newest reading, or nothing.
    pub(crate) fn select(&self, key: Option<ProcessKey>) {
        if key == self.selected_key_now() {
            return;
        }
        let selected = key.and_then(|key| {
            self.processes.with_untracked(|processes| {
                processes
                    .iter()
                    .find(|process| process.info.key == key)
                    .map(|process| Selected {
                        process: Rc::clone(process),
                        exited: false,
                    })
            })
        });
        batch(|| {
            self.selected.set(selected);
            self.request_command_line();
        });
    }

    /// Asks for the command line of the selection, if it can be shown.
    fn request_command_line(&self) {
        if !self.details_open.get_untracked() {
            return;
        }
        let Some(key) = self.selected_key_now() else {
            return;
        };
        let known = self
            .command_line
            .with_untracked(|line| line.as_ref().is_some_and(|(known, _)| *known == key));
        if !known {
            (self.commands)(Command::CommandLine(key));
        }
    }

    /// The row index of the selection.
    pub(crate) fn selected_index(&self) -> Option<usize> {
        let key = self.selected_key_now()?;
        self.rows
            .with_untracked(|rows| rows.iter().position(|row| row.key() == key))
    }

    /// Moves the selection through the rows and returns the new row index.
    pub(crate) fn move_selection(&self, step: Move) -> Option<usize> {
        let count = self.rows.with_untracked(Vec::len);
        let last = count.checked_sub(1)?;
        let index = match (self.selected_index(), step) {
            (_, Move::First) | (None, Move::Up | Move::Down | Move::PageUp(_)) => 0,
            (_, Move::Last) => last,
            (None, Move::PageDown(page)) => page.min(last),
            (Some(index), Move::Up) => index.saturating_sub(1),
            (Some(index), Move::Down) => (index + 1).min(last),
            (Some(index), Move::PageUp(page)) => index.saturating_sub(page),
            (Some(index), Move::PageDown(page)) => (index + page).min(last),
        };
        let key = self.rows.with_untracked(|rows| rows[index].key());
        self.select(Some(key));
        Some(index)
    }

    /// Right arrow in the tree: opens a closed branch, then steps into it.
    pub(crate) fn expand_or_descend(&self) -> Option<usize> {
        let index = self.selected_index()?;
        let row = self.rows.with_untracked(|rows| rows[index].clone());
        if !row.children {
            return Some(index);
        }
        if row.expanded {
            self.move_selection(Move::Down)
        } else {
            self.toggle_expanded(row.key());
            Some(index)
        }
    }

    /// Left arrow in the tree: closes an open branch, else selects the parent.
    pub(crate) fn collapse_or_ascend(&self) -> Option<usize> {
        let index = self.selected_index()?;
        let row = self.rows.with_untracked(|rows| rows[index].clone());
        if row.expanded {
            self.toggle_expanded(row.key());
            return Some(index);
        }
        let parent = self.rows.with_untracked(|rows| {
            rows[..index]
                .iter()
                .rposition(|above| above.depth < row.depth)
        })?;
        let key = self.rows.with_untracked(|rows| rows[parent].key());
        self.select(Some(key));
        Some(parent)
    }

    /// Opens or closes a branch of the tree. Searching shows every branch.
    pub(crate) fn toggle_expanded(&self, key: ProcessKey) {
        self.collapsed.update(|collapsed| {
            if !collapsed.remove(&key) {
                collapsed.insert(key);
            }
        });
    }

    /// The running parent of the selection.
    pub(crate) fn parent_of_selected(&self) -> Option<Rc<Process>> {
        let parent = self
            .selected
            .with(|selected| selected.as_ref().map(|s| s.process.info.parent))?;
        self.processes.with(|processes| {
            processes
                .iter()
                .find(|process| process.info.key.pid == parent)
                .cloned()
        })
    }

    pub(crate) fn sort_by(&self, column: Column) {
        self.sort.set(self.sort.get_untracked().pressed(column));
    }

    pub(crate) fn toggle_tree(&self) {
        self.tree.set(!self.tree.get_untracked());
    }

    pub(crate) fn toggle_details(&self) {
        self.set_details_open(!self.details_open.get_untracked());
    }

    pub(crate) fn set_details_open(&self, open: bool) {
        batch(|| {
            self.details_open.set(open);
            self.request_command_line();
        });
    }

    /// Opens the confirmation for the selected process. Nothing is sent yet.
    pub(crate) fn request_end(&self, how: Termination) {
        let Some(selected) = self.selected.get_untracked() else {
            return;
        };
        let info = &selected.process.info;
        if selected.exited {
            self.notify(Notice {
                failed: true,
                title: format!("{} already exited", info.name),
                detail: String::from("There is nothing left to quit."),
            });
            return;
        }
        if info.key.pid <= 1 {
            self.notify(Notice {
                failed: true,
                title: format!("{} cannot be quit", info.name),
                detail: SignalError::Refused(i64::from(info.key.pid)).to_string(),
            });
            return;
        }
        batch(|| {
            self.pending.set(Some(PendingEnd {
                key: info.key,
                name: info.name.clone(),
                how,
                is_self: info.key.pid == std::process::id(),
            }));
            self.confirm_open.set(true);
        });
    }

    /// Sends the confirmed signal.
    pub(crate) fn confirm_end(&self) {
        let Some(pending) = self.pending.get_untracked() else {
            return;
        };
        batch(|| {
            self.in_flight
                .update(|sent| drop(sent.insert(pending.key, pending.name.clone())));
            self.cancel_end();
        });
        (self.commands)(Command::End {
            key: pending.key,
            how: pending.how,
        });
    }

    /// Closes the confirmation without sending anything.
    pub(crate) fn cancel_end(&self) {
        batch(|| {
            self.confirm_open.set(false);
            self.pending.set(None);
        });
    }

    fn ended(&self, key: ProcessKey, how: Termination, result: Result<(), SignalError>) {
        let mut name = None;
        self.in_flight.update(|sent| name = sent.remove(&key));
        let name = name.unwrap_or_else(|| format!("Process {}", key.pid));
        let notice = match result {
            Ok(()) => Notice {
                failed: false,
                title: match how {
                    Termination::Quit => format!("Asked {name} to quit"),
                    Termination::Force => format!("Force quit {name}"),
                },
                detail: match how {
                    Termination::Quit => {
                        String::from("It may still save its work before it exits.")
                    }
                    Termination::Force => format!("PID {} was stopped at once.", key.pid),
                },
            },
            Err(error) => Notice {
                failed: true,
                title: format!("Could not quit {name}"),
                detail: error.to_string(),
            },
        };
        self.notify(notice);
    }

    fn notify(&self, notice: Notice) {
        self.notices.update(|notices| notices.push(notice));
    }

    pub(crate) fn set_interval(&self, interval: Duration) {
        if interval == self.interval.get_untracked() {
            return;
        }
        self.interval.set(interval);
        (self.commands)(Command::Interval(interval));
    }

    pub(crate) fn toggle_pause(&self) {
        let paused = !self.paused.get_untracked();
        self.paused.set(paused);
        (self.commands)(Command::Pause(paused));
    }

    pub(crate) fn refresh(&self) {
        (self.commands)(Command::Refresh);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::sample::ProcessInfo;

    pub(crate) fn reading(at: u64, pids: &[u32]) -> Update {
        Update::Reading(Box::new(Reading {
            at: Duration::from_secs(at),
            cpu: Some(10.0),
            processes: pids
                .iter()
                .map(|&pid| Process {
                    info: ProcessInfo {
                        key: ProcessKey {
                            pid,
                            start: u64::from(pid),
                        },
                        name: format!("p{pid}"),
                        ..ProcessInfo::default()
                    },
                    cpu: Some(pid as f32),
                })
                .collect(),
            ..Reading::default()
        }))
    }

    fn state() -> (AppState, Rc<RefCell<Vec<Command>>>) {
        let sent = Rc::new(RefCell::new(Vec::new()));
        let capture = Rc::clone(&sent);
        let state = AppState::new(move |command| capture.borrow_mut().push(command));
        (state, sent)
    }

    fn key(pid: u32) -> ProcessKey {
        ProcessKey {
            pid,
            start: u64::from(pid),
        }
    }

    #[test]
    fn selection_follows_the_process_through_new_readings() {
        let (state, sent) = state();
        state.apply(reading(0, &[10, 20, 30]));
        state.select(Some(key(20)));
        assert_eq!(*sent.borrow(), [Command::CommandLine(key(20))]);
        assert_eq!(state.selected_index(), Some(1));

        state.apply(reading(2, &[40, 20]));
        assert_eq!(state.selected_index(), Some(1));
        assert!(!state.selected.get().expect("selected").exited);

        state.apply(reading(4, &[40]));
        assert!(state.selected.get().expect("kept").exited);
        assert_eq!(state.selected_index(), None);
    }

    #[test]
    fn keyboard_steps_stay_inside_the_rows() {
        let (state, _sent) = state();
        assert_eq!(state.move_selection(Move::Down), None);
        state.apply(reading(0, &[10, 20, 30]));
        // Sorted by CPU: 30, 20, 10.
        assert_eq!(state.move_selection(Move::Down), Some(0));
        assert_eq!(state.selected_key_now(), Some(key(30)));
        assert_eq!(state.move_selection(Move::Up), Some(0));
        assert_eq!(state.move_selection(Move::PageDown(10)), Some(2));
        assert_eq!(state.move_selection(Move::Down), Some(2));
        assert_eq!(state.move_selection(Move::First), Some(0));
        assert_eq!(state.move_selection(Move::Last), Some(2));
    }

    #[test]
    fn ending_needs_a_confirmation_and_reports_the_outcome() {
        let (state, sent) = state();
        state.set_details_open(false);
        state.apply(reading(0, &[1, 20]));

        state.select(Some(key(1)));
        state.request_end(Termination::Force);
        assert!(!state.confirm_open.get(), "PID 1 is refused");
        assert!(state.notices.get()[0].failed);

        state.select(Some(key(20)));
        state.request_end(Termination::Quit);
        assert!(state.confirm_open.get());
        assert!(
            sent.borrow().is_empty(),
            "nothing is sent before the answer"
        );
        state.cancel_end();
        state.confirm_end();
        assert!(sent.borrow().is_empty(), "a cancelled request stays unsent");

        state.request_end(Termination::Quit);
        state.confirm_end();
        assert_eq!(
            *sent.borrow(),
            [Command::End {
                key: key(20),
                how: Termination::Quit
            }]
        );
        state.apply(Update::Ended {
            key: key(20),
            how: Termination::Quit,
            result: Err(SignalError::Denied(20)),
        });
        let notice = state.notices.get().pop().expect("notice");
        assert_eq!(notice.title, "Could not quit p20");
        assert!(notice.detail.contains("20"), "{}", notice.detail);
    }

    #[test]
    fn long_holes_break_the_chart_and_errors_clear_with_a_reading() {
        let (state, _sent) = state();
        state.apply(reading(0, &[]));
        state.apply(reading(2, &[]));
        state.apply(Update::Failed(String::from("ps failed")));
        assert_eq!(state.error.get().as_deref(), Some("ps failed"));
        state.apply(reading(600, &[]));
        assert_eq!(state.error.get(), None);
        let history = state.history.get();
        assert_eq!(history.len(), 1, "older points left the window");
        assert!(history.latest().expect("point").gap);
    }

    #[test]
    fn controls_send_their_commands_once() {
        let (state, sent) = state();
        state.set_interval(DEFAULT_INTERVAL);
        state.set_interval(Duration::from_secs(5));
        state.toggle_pause();
        state.toggle_pause();
        state.refresh();
        assert_eq!(
            *sent.borrow(),
            [
                Command::Interval(Duration::from_secs(5)),
                Command::Pause(true),
                Command::Pause(false),
                Command::Refresh,
            ]
        );
    }
}
