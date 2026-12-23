//! Reading the machine: processes, CPU, memory and load.
//!
//! Every operating system has one [`Sampler`]. All of them are compiled and
//! their parsers are tested on every host; [`platform_sampler`] picks the one
//! that runs.

use std::fmt;
use std::time::Duration;

mod command;
pub mod linux;
pub mod macos;
mod rates;
mod unix;
pub mod windows;

pub use rates::{Process, Reading, Tracker};

/// Identifies one process across samples.
///
/// The operating system reuses process IDs, so the start time is part of the
/// identity.
///
/// # Example
///
/// ```rust
/// use system_monitor::sample::ProcessKey;
///
/// let first = ProcessKey { pid: 42, start: 100 };
/// let reused = ProcessKey { pid: 42, start: 900 };
/// assert_ne!(first, reused);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ProcessKey {
    /// Process ID.
    pub pid: u32,
    /// Start time in a unit of the platform; only compared for equality.
    pub start: u64,
}

/// What a process is doing.
///
/// # Example
///
/// ```rust
/// use system_monitor::sample::ProcessState;
///
/// assert_eq!(ProcessState::Zombie.label(), "Zombie");
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ProcessState {
    /// On a CPU or ready to run.
    Running,
    /// Waiting for an event.
    Sleeping,
    /// Sleeping for a long time.
    Idle,
    /// Waiting in the kernel, usually for a disk.
    Waiting,
    /// Suspended.
    Stopped,
    /// Exited, but not yet collected by its parent.
    Zombie,
    /// The platform does not report a state.
    #[default]
    Unknown,
}

impl ProcessState {
    /// The word shown in the details panel.
    ///
    /// # Example
    ///
    /// ```rust
    /// use system_monitor::sample::ProcessState;
    ///
    /// assert_eq!(ProcessState::Running.label(), "Running");
    /// ```
    pub fn label(self) -> &'static str {
        match self {
            Self::Running => "Running",
            Self::Sleeping => "Sleeping",
            Self::Idle => "Idle",
            Self::Waiting => "Waiting on I/O",
            Self::Stopped => "Stopped",
            Self::Zombie => "Zombie",
            Self::Unknown => "Unknown",
        }
    }

    /// Maps the state letter of `ps` and `/proc`.
    fn from_letter(letter: char) -> Self {
        match letter {
            'R' => Self::Running,
            'S' => Self::Sleeping,
            'I' => Self::Idle,
            'D' | 'U' => Self::Waiting,
            'T' | 't' => Self::Stopped,
            'Z' | 'X' => Self::Zombie,
            _ => Self::Unknown,
        }
    }
}

/// One process as the platform reports it.
///
/// # Example
///
/// ```rust
/// use system_monitor::sample::{ProcessInfo, ProcessKey};
///
/// let info = ProcessInfo {
///     key: ProcessKey { pid: 7, start: 1 },
///     name: String::from("editor"),
///     ..ProcessInfo::default()
/// };
/// assert_eq!(info.key.pid, 7);
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProcessInfo {
    /// Identity across samples.
    pub key: ProcessKey,
    /// Parent process ID, `0` when there is none.
    pub parent: u32,
    /// Owner, empty when the platform does not report it.
    pub user: String,
    /// Short name of the program.
    pub name: String,
    /// Path of the executable or the command line, as far as the sample has it.
    pub path: String,
    /// Run state.
    pub state: ProcessState,
    /// Resident memory in bytes.
    pub memory: u64,
    /// CPU time used since the process started.
    pub cpu_time: Duration,
    /// Number of threads, where the platform reports it.
    pub threads: Option<u32>,
    /// Start time in seconds since the Unix epoch.
    pub started: Option<u64>,
}

impl Default for ProcessKey {
    fn default() -> Self {
        Self { pid: 0, start: 0 }
    }
}

/// Physical memory and swap, in bytes.
///
/// # Example
///
/// ```rust
/// use system_monitor::sample::Memory;
///
/// let memory = Memory { total: 16, used: 4, swap_total: 0, swap_used: 0 };
/// assert_eq!(memory.share(), 0.25);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Memory {
    /// Installed memory.
    pub total: u64,
    /// Memory in use, without caches the system can drop.
    pub used: u64,
    /// Size of the swap space.
    pub swap_total: u64,
    /// Swap space in use.
    pub swap_used: u64,
}

impl Memory {
    /// Used memory as a share of the total, from 0 to 1.
    ///
    /// # Example
    ///
    /// ```rust
    /// use system_monitor::sample::Memory;
    ///
    /// assert_eq!(Memory::default().share(), 0.0);
    /// ```
    pub fn share(self) -> f64 {
        if self.total == 0 {
            0.0
        } else {
            (self.used as f64 / self.total as f64).clamp(0.0, 1.0)
        }
    }
}

/// Cumulative CPU time of the whole machine, in clock ticks.
///
/// # Example
///
/// ```rust
/// use system_monitor::sample::CpuTicks;
///
/// let ticks = CpuTicks { busy: 25, total: 100 };
/// assert!(ticks.busy < ticks.total);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CpuTicks {
    /// Ticks spent working.
    pub busy: u64,
    /// All ticks, idle time included.
    pub total: u64,
}

/// One reading of the machine, with cumulative CPU times.
///
/// [`Tracker`] turns two snapshots into CPU shares.
///
/// # Example
///
/// ```rust
/// use system_monitor::sample::Snapshot;
///
/// let snapshot = Snapshot { cores: 8, ..Snapshot::default() };
/// assert!(snapshot.processes.is_empty());
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    /// All processes.
    pub processes: Vec<ProcessInfo>,
    /// Memory and swap.
    pub memory: Memory,
    /// Load averages over 1, 5 and 15 minutes; Windows has none.
    pub load: Option<[f64; 3]>,
    /// Number of logical processors.
    pub cores: u32,
    /// Machine-wide CPU time. Without it, the process times are summed.
    pub ticks: Option<CpuTicks>,
    /// Wall clock time of the sample in seconds since the Unix epoch.
    pub now: u64,
    /// Boot time in seconds since the Unix epoch.
    pub booted: Option<u64>,
}

/// The machine could not be read.
///
/// # Example
///
/// ```rust
/// use system_monitor::sample::SampleError;
///
/// let error = SampleError(String::from("ps is missing"));
/// assert_eq!(error.to_string(), "ps is missing");
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SampleError(pub String);

impl fmt::Display for SampleError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for SampleError {}

/// How to end a process.
///
/// # Example
///
/// ```rust
/// use system_monitor::sample::Termination;
///
/// assert_ne!(Termination::Quit, Termination::Force);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Termination {
    /// Ask the process to quit (`SIGTERM`); it may save its work or refuse.
    Quit,
    /// End it at once (`SIGKILL`).
    Force,
}

/// Why a process was not ended.
///
/// # Example
///
/// ```rust
/// use system_monitor::sample::SignalError;
///
/// let message = SignalError::Refused(1).to_string();
/// assert!(message.contains("protected"));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SignalError {
    /// The PID must never be signalled: 0, 1 or negative.
    Refused(i64),
    /// The process has exited.
    Gone(u32),
    /// The PID now belongs to another process.
    Replaced(u32),
    /// The user may not signal this process.
    Denied(u32),
    /// Anything else, in the words of the system.
    Failed(String),
}

impl fmt::Display for SignalError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused(pid) => {
                write!(formatter, "PID {pid} is protected. Nothing was sent.")
            }
            Self::Gone(pid) => write!(formatter, "Process {pid} has already exited."),
            Self::Replaced(pid) => write!(
                formatter,
                "PID {pid} now belongs to another process. Nothing was sent."
            ),
            Self::Denied(pid) => write!(
                formatter,
                "No permission to end process {pid}. It belongs to another user or the system."
            ),
            Self::Failed(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for SignalError {}

/// The platform side of the monitor. One implementation per operating system.
///
/// # Example
///
/// ```rust,no_run
/// use system_monitor::sample::{Sampler, platform_sampler};
///
/// let mut sampler = platform_sampler();
/// let snapshot = sampler.sample()?;
/// println!("{} processes", snapshot.processes.len());
/// # Ok::<(), system_monitor::sample::SampleError>(())
/// ```
pub trait Sampler: Send {
    /// Reads the machine once.
    ///
    /// # Errors
    ///
    /// Returns [`SampleError`] when a source cannot be read or understood.
    fn sample(&mut self) -> Result<Snapshot, SampleError>;

    /// The start value of the process that has this PID right now, or `None`
    /// when there is none.
    ///
    /// # Errors
    ///
    /// Returns [`SampleError`] when the platform cannot be asked.
    fn start_of(&mut self, pid: u32) -> Result<Option<u64>, SampleError>;

    /// The full command line of a process, when it can be read.
    ///
    /// # Errors
    ///
    /// Returns [`SampleError`] when the platform cannot be asked.
    fn command_line(&mut self, pid: u32) -> Result<Option<String>, SampleError>;

    /// Sends the signal. Call [`end_process`] instead, which checks the
    /// identity first.
    ///
    /// # Errors
    ///
    /// Returns [`SignalError`] when the system refuses.
    fn signal(&mut self, pid: u32, how: Termination) -> Result<(), SignalError>;
}

/// Ends the process that was shown to the user, and no other.
///
/// PID and start time are read again right before the signal. PID 0, PID 1
/// and negative values are refused.
///
/// # Errors
///
/// Returns [`SignalError`] when nothing was sent or the system refused.
///
/// # Example
///
/// ```rust,no_run
/// use system_monitor::sample::{SignalError, Termination, end_process, platform_sampler};
///
/// let mut sampler = platform_sampler();
/// let refused = end_process(sampler.as_mut(), 1, 0, Termination::Quit);
/// assert_eq!(refused, Err(SignalError::Refused(1)));
/// ```
pub fn end_process(
    sampler: &mut dyn Sampler,
    pid: i64,
    start: u64,
    how: Termination,
) -> Result<(), SignalError> {
    let target = match u32::try_from(pid) {
        Ok(target) if target > 1 && i32::try_from(target).is_ok() => target,
        _ => return Err(SignalError::Refused(pid)),
    };
    match sampler.start_of(target) {
        Ok(None) => Err(SignalError::Gone(target)),
        Ok(Some(current)) if current != start => Err(SignalError::Replaced(target)),
        Ok(Some(_)) => sampler.signal(target, how),
        Err(error) => Err(SignalError::Failed(format!(
            "Could not check process {target}, so nothing was sent: {error}"
        ))),
    }
}

/// The sampler for the operating system the app was built for.
///
/// Linux reads `/proc`, Windows asks PowerShell, everything else uses the BSD
/// tools of macOS.
///
/// # Example
///
/// ```rust,no_run
/// let mut sampler = system_monitor::sample::platform_sampler();
/// let _snapshot = sampler.sample();
/// ```
pub fn platform_sampler() -> Box<dyn Sampler> {
    if cfg!(target_os = "linux") {
        Box::new(linux::LinuxSampler::new())
    } else if cfg!(windows) {
        Box::new(windows::WindowsSampler::new())
    } else {
        Box::new(macos::MacSampler::new())
    }
}

/// Seconds since the Unix epoch, `0` for a clock set before 1970.
fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sampler that knows one process and records every signal.
    struct One {
        pid: u32,
        start: u64,
        sent: Vec<(u32, Termination)>,
    }

    impl Sampler for One {
        fn sample(&mut self) -> Result<Snapshot, SampleError> {
            Ok(Snapshot::default())
        }

        fn start_of(&mut self, pid: u32) -> Result<Option<u64>, SampleError> {
            Ok((pid == self.pid).then_some(self.start))
        }

        fn command_line(&mut self, _pid: u32) -> Result<Option<String>, SampleError> {
            Ok(None)
        }

        fn signal(&mut self, pid: u32, how: Termination) -> Result<(), SignalError> {
            self.sent.push((pid, how));
            Ok(())
        }
    }

    fn one() -> One {
        One {
            pid: 500,
            start: 77,
            sent: Vec::new(),
        }
    }

    #[test]
    fn protected_and_negative_pids_are_never_signalled() {
        let mut sampler = one();
        for pid in [0, 1, -1, -500, i64::from(u32::MAX), i64::MAX] {
            assert_eq!(
                end_process(&mut sampler, pid, 77, Termination::Force),
                Err(SignalError::Refused(pid))
            );
        }
        assert!(sampler.sent.is_empty());
    }

    #[test]
    fn a_reused_pid_is_not_signalled() {
        let mut sampler = one();
        assert_eq!(
            end_process(&mut sampler, 500, 76, Termination::Quit),
            Err(SignalError::Replaced(500))
        );
        assert_eq!(
            end_process(&mut sampler, 501, 77, Termination::Quit),
            Err(SignalError::Gone(501))
        );
        assert!(sampler.sent.is_empty());
    }

    #[test]
    fn the_matching_process_gets_the_signal() {
        let mut sampler = one();
        assert_eq!(
            end_process(&mut sampler, 500, 77, Termination::Quit),
            Ok(())
        );
        assert_eq!(sampler.sent, [(500, Termination::Quit)]);
    }
}
