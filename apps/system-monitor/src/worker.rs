//! The one thread that reads the machine and sends signals.
//!
//! Sampling and signalling share a thread, so two samples never overlap and a
//! signal never races one. The thread sleeps until the next sample is due or a
//! [`Command`] arrives.

use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use crate::sample::{
    ProcessKey, Reading, SampleError, Sampler, SignalError, Termination, Tracker, end_process,
};

/// Delay of the second sample, so processor shares appear right away.
const WARM_UP: Duration = Duration::from_millis(500);

/// Time a process gets to exit before the list is read again.
const SETTLE: Duration = Duration::from_millis(400);

/// What the interface asks the sampling thread to do.
///
/// # Example
///
/// ```rust
/// use std::time::Duration;
/// use system_monitor::worker::Command;
///
/// let command = Command::Interval(Duration::from_secs(5));
/// assert_ne!(command, Command::Refresh);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Sample this often.
    Interval(Duration),
    /// Stop (`true`) or continue (`false`) sampling.
    Pause(bool),
    /// Sample once now, also while paused.
    Refresh,
    /// Read the command line of one process.
    CommandLine(ProcessKey),
    /// End a process after the user confirmed it.
    End {
        /// The process the user saw.
        key: ProcessKey,
        /// Quit or force quit.
        how: Termination,
    },
    /// Leave the thread.
    Shutdown,
}

/// What the sampling thread reports.
///
/// # Example
///
/// ```rust
/// use system_monitor::worker::Update;
///
/// let update = Update::Failed(String::from("ps is missing"));
/// assert!(matches!(update, Update::Failed(_)));
/// ```
#[derive(Clone, Debug, PartialEq)]
pub enum Update {
    /// A new reading.
    Reading(Box<Reading>),
    /// A sample failed; the next one is still scheduled.
    Failed(String),
    /// The answer to [`Command::CommandLine`].
    CommandLine(ProcessKey, Option<String>),
    /// The answer to [`Command::End`].
    Ended {
        /// The process that was meant.
        key: ProcessKey,
        /// Quit or force quit.
        how: Termination,
        /// Whether the signal was sent.
        result: Result<(), SignalError>,
    },
}

/// Drops command line requests that a later one replaces. Holding an arrow key
/// selects rows faster than the lines can be read, and every read delays the
/// next sample.
fn coalesce(commands: &mut Vec<Command>) {
    let Some(last) = commands
        .iter()
        .rposition(|command| matches!(command, Command::CommandLine(_)))
    else {
        return;
    };
    let mut index = 0;
    commands.retain(|command| {
        let keep = index == last || !matches!(command, Command::CommandLine(_));
        index += 1;
        keep
    });
}

/// The schedule of the sampling thread, separate from the thread so it can be
/// driven with chosen points in time.
///
/// # Example
///
/// ```rust,no_run
/// use std::time::{Duration, Instant};
/// use system_monitor::sample::platform_sampler;
/// use system_monitor::worker::Schedule;
///
/// let start = Instant::now();
/// let mut schedule = Schedule::new(platform_sampler(), Duration::from_secs(2), start);
/// assert_eq!(schedule.wait(start), Some(Duration::ZERO));
/// schedule.sample(start, &mut |update| println!("{update:?}"));
/// ```
pub struct Schedule {
    sampler: Box<dyn Sampler>,
    tracker: Tracker,
    interval: Duration,
    paused: bool,
    started: Instant,
    /// Time of the next sample, `None` while paused.
    due: Option<Instant>,
    /// Whether a second sample has to follow soon.
    warm_up: bool,
    /// Whether the next sample only restarts the rates after a pause.
    priming: bool,
    /// Whether the next delivered reading follows an interruption.
    gap: bool,
}

impl Schedule {
    /// A schedule whose first sample is due immediately.
    ///
    /// # Example
    ///
    /// ```rust,no_run
    /// use std::time::{Duration, Instant};
    /// use system_monitor::sample::platform_sampler;
    /// use system_monitor::worker::Schedule;
    ///
    /// let schedule = Schedule::new(platform_sampler(), Duration::from_secs(2), Instant::now());
    /// ```
    pub fn new(sampler: Box<dyn Sampler>, interval: Duration, now: Instant) -> Self {
        Self {
            sampler,
            tracker: Tracker::default(),
            interval,
            paused: false,
            started: now,
            due: Some(now),
            warm_up: true,
            priming: false,
            gap: false,
        }
    }

    /// How long to sleep, or `None` to sleep until a command arrives.
    ///
    /// # Example
    ///
    /// ```rust,no_run
    /// # use std::time::{Duration, Instant};
    /// # use system_monitor::sample::platform_sampler;
    /// # use system_monitor::worker::{Command, Schedule};
    /// let now = Instant::now();
    /// let mut schedule = Schedule::new(platform_sampler(), Duration::from_secs(2), now);
    /// schedule.command(Command::Pause(true), now, &mut |_| {});
    /// assert_eq!(schedule.wait(now), None);
    /// ```
    pub fn wait(&self, now: Instant) -> Option<Duration> {
        self.due.map(|due| due.saturating_duration_since(now))
    }

    /// Reads the machine once and plans the next sample.
    ///
    /// # Example
    ///
    /// ```rust,no_run
    /// # use std::time::{Duration, Instant};
    /// # use system_monitor::sample::platform_sampler;
    /// # use system_monitor::worker::Schedule;
    /// let now = Instant::now();
    /// let mut schedule = Schedule::new(platform_sampler(), Duration::from_secs(2), now);
    /// schedule.sample(now, &mut |update| println!("{update:?}"));
    /// ```
    pub fn sample(&mut self, now: Instant, deliver: &mut dyn FnMut(Update)) {
        let primed_only = std::mem::take(&mut self.priming);
        let result = self.sampler.sample();
        let next = if primed_only || std::mem::take(&mut self.warm_up) {
            WARM_UP
        } else {
            self.interval
        };
        // Planned from the start of this sample, so slow tools do not stretch
        // the interval further than their own duration.
        self.due = (!self.paused).then_some(now + next);
        match result {
            Ok(snapshot) => {
                let at = now.saturating_duration_since(self.started);
                let mut reading = self.tracker.derive(snapshot, at);
                if !primed_only {
                    reading.gap = std::mem::take(&mut self.gap);
                    deliver(Update::Reading(Box::new(reading)));
                }
            }
            Err(SampleError(message)) => deliver(Update::Failed(message)),
        }
    }

    /// Applies one command. Returns `false` when the thread should end.
    ///
    /// # Example
    ///
    /// ```rust,no_run
    /// # use std::time::{Duration, Instant};
    /// # use system_monitor::sample::platform_sampler;
    /// # use system_monitor::worker::{Command, Schedule};
    /// let now = Instant::now();
    /// let mut schedule = Schedule::new(platform_sampler(), Duration::from_secs(2), now);
    /// assert!(!schedule.command(Command::Shutdown, now, &mut |_| {}));
    /// ```
    pub fn command(
        &mut self,
        command: Command,
        now: Instant,
        deliver: &mut dyn FnMut(Update),
    ) -> bool {
        match command {
            Command::Interval(interval) => {
                self.interval = interval;
                if let Some(due) = self.due {
                    self.due = Some(due.min(now + interval));
                }
            }
            Command::Pause(paused) => {
                if paused != self.paused {
                    self.paused = paused;
                    self.due = (!paused).then_some(now);
                    if !paused {
                        // Shares over the whole pause would describe nothing
                        // the user saw.
                        self.tracker = Tracker::default();
                        self.priming = true;
                        self.gap = true;
                    }
                }
            }
            Command::Refresh => self.due = Some(now),
            Command::CommandLine(key) => {
                let line = match self.sampler.start_of(key.pid) {
                    Ok(Some(start)) if start == key.start => {
                        self.sampler.command_line(key.pid).ok().flatten()
                    }
                    _ => None,
                };
                deliver(Update::CommandLine(key, line));
            }
            Command::End { key, how } => {
                let result = end_process(self.sampler.as_mut(), i64::from(key.pid), key.start, how);
                // The list should show the outcome, also while paused.
                self.due = Some(self.due.map_or(now + SETTLE, |due| due.min(now + SETTLE)));
                deliver(Update::Ended { key, how, result });
            }
            Command::Shutdown => return false,
        }
        true
    }
}

/// The running sampling thread. Dropping it stops the thread.
///
/// # Example
///
/// ```rust,no_run
/// use std::time::Duration;
/// use system_monitor::sample::platform_sampler;
/// use system_monitor::worker::{Command, Worker};
///
/// let worker = Worker::spawn(platform_sampler(), Duration::from_secs(2), |update| {
///     println!("{update:?}");
/// });
/// worker.send(Command::Refresh);
/// ```
pub struct Worker {
    commands: mpsc::Sender<Command>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Worker {
    /// Starts sampling. `deliver` runs on the worker thread.
    ///
    /// # Example
    ///
    /// ```rust,no_run
    /// use std::time::Duration;
    /// use system_monitor::sample::platform_sampler;
    /// use system_monitor::worker::Worker;
    ///
    /// let worker = Worker::spawn(platform_sampler(), Duration::from_secs(2), |_update| {});
    /// ```
    pub fn spawn(
        sampler: Box<dyn Sampler>,
        interval: Duration,
        mut deliver: impl FnMut(Update) + Send + 'static,
    ) -> Self {
        let (commands, inbox) = mpsc::channel();
        let thread = thread::spawn(move || {
            let mut schedule = Schedule::new(sampler, interval, Instant::now());
            'run: loop {
                let command = match schedule.wait(Instant::now()) {
                    Some(wait) => inbox.recv_timeout(wait),
                    None => inbox.recv().map_err(|_| RecvTimeoutError::Disconnected),
                };
                match command {
                    Ok(command) => {
                        let mut queued = vec![command];
                        queued.extend(inbox.try_iter());
                        coalesce(&mut queued);
                        for command in queued {
                            if !schedule.command(command, Instant::now(), &mut deliver) {
                                break 'run;
                            }
                        }
                    }
                    Err(RecvTimeoutError::Timeout) => {
                        schedule.sample(Instant::now(), &mut deliver);
                    }
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            }
        });
        Self {
            commands,
            thread: Some(thread),
        }
    }

    /// A handle that queues commands for the thread.
    ///
    /// # Example
    ///
    /// ```rust,no_run
    /// # use std::time::Duration;
    /// # use system_monitor::sample::platform_sampler;
    /// # use system_monitor::worker::{Command, Worker};
    /// let worker = Worker::spawn(platform_sampler(), Duration::from_secs(2), |_| {});
    /// let sender = worker.sender();
    /// sender.send(Command::Pause(true)).ok();
    /// ```
    pub fn sender(&self) -> mpsc::Sender<Command> {
        self.commands.clone()
    }

    /// Queues one command.
    ///
    /// # Example
    ///
    /// ```rust,no_run
    /// # use std::time::Duration;
    /// # use system_monitor::sample::platform_sampler;
    /// # use system_monitor::worker::{Command, Worker};
    /// let worker = Worker::spawn(platform_sampler(), Duration::from_secs(2), |_| {});
    /// worker.send(Command::Refresh);
    /// ```
    pub fn send(&self, command: Command) {
        // The thread only ends with the worker.
        let _ = self.commands.send(command);
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.send(Command::Shutdown);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::sample::{ProcessInfo, Snapshot};

    #[test]
    fn only_the_newest_command_line_request_is_read() {
        let line = |pid| Command::CommandLine(ProcessKey { pid, start: 1 });
        let mut queued = vec![
            line(1),
            Command::Refresh,
            line(2),
            Command::Pause(true),
            line(3),
        ];
        coalesce(&mut queued);
        assert_eq!(queued, [Command::Refresh, Command::Pause(true), line(3)]);
        let mut queued = vec![Command::Refresh];
        coalesce(&mut queued);
        assert_eq!(queued, [Command::Refresh]);
    }

    /// Counts samples and signals; every sample has one process.
    #[derive(Clone, Default)]
    struct Fake {
        calls: Arc<Mutex<Vec<String>>>,
        fail: bool,
    }

    impl Sampler for Fake {
        fn sample(&mut self) -> Result<Snapshot, SampleError> {
            self.calls.lock().expect("calls").push("sample".into());
            if self.fail {
                return Err(SampleError(String::from("no data")));
            }
            Ok(Snapshot {
                processes: vec![ProcessInfo::default()],
                cores: 1,
                ..Snapshot::default()
            })
        }

        fn start_of(&mut self, pid: u32) -> Result<Option<u64>, SampleError> {
            Ok(Some(u64::from(pid) * 10))
        }

        fn command_line(&mut self, pid: u32) -> Result<Option<String>, SampleError> {
            Ok(Some(format!("/bin/tool --pid {pid}")))
        }

        fn signal(&mut self, pid: u32, how: Termination) -> Result<(), SignalError> {
            self.calls
                .lock()
                .expect("calls")
                .push(format!("{how:?} {pid}"));
            Ok(())
        }
    }

    const INTERVAL: Duration = Duration::from_secs(2);

    fn run(schedule: &mut Schedule, now: Instant) -> Vec<Update> {
        let mut updates = Vec::new();
        schedule.sample(now, &mut |update| updates.push(update));
        updates
    }

    fn send(schedule: &mut Schedule, command: Command, now: Instant) -> Vec<Update> {
        let mut updates = Vec::new();
        assert!(schedule.command(command, now, &mut |update| updates.push(update)));
        updates
    }

    fn reading(updates: &[Update]) -> &Reading {
        match updates {
            [Update::Reading(reading)] => reading,
            other => panic!("expected one reading, got {other:?}"),
        }
    }

    #[test]
    fn the_second_sample_follows_fast_and_later_ones_keep_the_interval() {
        let start = Instant::now();
        let mut schedule = Schedule::new(Box::new(Fake::default()), INTERVAL, start);
        assert_eq!(schedule.wait(start), Some(Duration::ZERO));
        assert_eq!(reading(&run(&mut schedule, start)).cpu, None);
        assert_eq!(schedule.wait(start), Some(WARM_UP));
        let now = start + WARM_UP;
        assert!(reading(&run(&mut schedule, now)).cpu.is_some());
        assert_eq!(schedule.wait(now), Some(INTERVAL));
    }

    #[test]
    fn a_shorter_interval_takes_effect_at_once() {
        let start = Instant::now();
        let mut schedule = Schedule::new(Box::new(Fake::default()), INTERVAL, start);
        run(&mut schedule, start);
        run(&mut schedule, start);
        send(
            &mut schedule,
            Command::Interval(Duration::from_secs(1)),
            start,
        );
        assert_eq!(schedule.wait(start), Some(Duration::from_secs(1)));
        send(
            &mut schedule,
            Command::Interval(Duration::from_secs(10)),
            start,
        );
        assert_eq!(schedule.wait(start), Some(Duration::from_secs(1)));
    }

    #[test]
    fn pause_stops_sampling_and_resume_marks_a_gap() {
        let start = Instant::now();
        let fake = Fake::default();
        let mut schedule = Schedule::new(Box::new(fake.clone()), INTERVAL, start);
        run(&mut schedule, start);
        run(&mut schedule, start + WARM_UP);
        send(&mut schedule, Command::Pause(true), start);
        assert_eq!(schedule.wait(start), None);

        let later = start + Duration::from_secs(60);
        send(&mut schedule, Command::Pause(false), later);
        assert_eq!(schedule.wait(later), Some(Duration::ZERO));
        assert!(run(&mut schedule, later).is_empty(), "priming is not shown");
        assert_eq!(schedule.wait(later), Some(WARM_UP));
        let updates = run(&mut schedule, later + WARM_UP);
        let first = reading(&updates);
        assert!(first.gap);
        assert!(first.cpu.is_some());
        assert!(!reading(&run(&mut schedule, later + INTERVAL)).gap);
    }

    #[test]
    fn refresh_samples_once_while_paused() {
        let start = Instant::now();
        let mut schedule = Schedule::new(Box::new(Fake::default()), INTERVAL, start);
        send(&mut schedule, Command::Pause(true), start);
        send(&mut schedule, Command::Refresh, start);
        assert_eq!(schedule.wait(start), Some(Duration::ZERO));
        run(&mut schedule, start);
        assert_eq!(schedule.wait(start), None);
    }

    #[test]
    fn a_failed_sample_is_reported_and_tried_again() {
        let start = Instant::now();
        let fake = Fake {
            fail: true,
            ..Fake::default()
        };
        let mut schedule = Schedule::new(Box::new(fake), INTERVAL, start);
        assert_eq!(
            run(&mut schedule, start),
            [Update::Failed(String::from("no data"))]
        );
        assert!(schedule.wait(start).is_some());
    }

    #[test]
    fn ending_a_process_checks_its_identity_and_reads_the_list_again() {
        let start = Instant::now();
        let fake = Fake::default();
        let mut schedule = Schedule::new(Box::new(fake.clone()), INTERVAL, start);
        send(&mut schedule, Command::Pause(true), start);

        let stale = ProcessKey { pid: 50, start: 1 };
        let updates = send(
            &mut schedule,
            Command::End {
                key: stale,
                how: Termination::Force,
            },
            start,
        );
        assert!(matches!(
            updates.as_slice(),
            [Update::Ended {
                result: Err(SignalError::Replaced(50)),
                ..
            }]
        ));
        assert!(fake.calls.lock().expect("calls").is_empty());

        let key = ProcessKey {
            pid: 50,
            start: 500,
        };
        send(
            &mut schedule,
            Command::End {
                key,
                how: Termination::Quit,
            },
            start,
        );
        assert_eq!(*fake.calls.lock().expect("calls"), ["Quit 50"]);
        assert_eq!(schedule.wait(start), Some(SETTLE));
    }

    #[test]
    fn command_lines_are_only_read_for_the_same_process() {
        let start = Instant::now();
        let mut schedule = Schedule::new(Box::new(Fake::default()), INTERVAL, start);
        let same = ProcessKey { pid: 7, start: 70 };
        assert_eq!(
            send(&mut schedule, Command::CommandLine(same), start),
            [Update::CommandLine(
                same,
                Some(String::from("/bin/tool --pid 7"))
            )]
        );
        let other = ProcessKey { pid: 7, start: 1 };
        assert_eq!(
            send(&mut schedule, Command::CommandLine(other), start),
            [Update::CommandLine(other, None)]
        );
    }
}
