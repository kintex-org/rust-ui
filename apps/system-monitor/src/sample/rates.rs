//! Processor shares from the difference of two snapshots.

use std::collections::HashMap;
use std::time::Duration;

use super::{CpuTicks, Memory, ProcessInfo, ProcessKey, Snapshot};

/// A process with its processor share since the previous sample.
///
/// # Example
///
/// ```rust
/// use system_monitor::sample::{Process, ProcessInfo};
///
/// let process = Process { info: ProcessInfo::default(), cpu: Some(150.0) };
/// assert!(process.cpu > Some(100.0), "two busy cores");
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Process {
    /// What the platform reports.
    pub info: ProcessInfo,
    /// Share of one processor in percent, so busy threads can exceed 100.
    /// `None` until a second sample exists.
    pub cpu: Option<f32>,
}

/// A snapshot with processor shares, ready to show.
///
/// # Example
///
/// ```rust
/// use system_monitor::sample::Reading;
///
/// let reading = Reading { cpu: Some(12.5), ..Reading::default() };
/// assert!(reading.processes.is_empty());
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reading {
    /// Monotonic time of the sample, counted from the start of the monitor.
    pub at: Duration,
    /// Whether sampling was interrupted before this reading.
    pub gap: bool,
    /// Busy share of all processors, from 0 to 100.
    pub cpu: Option<f32>,
    /// Memory and swap.
    pub memory: Memory,
    /// Load averages, where the platform has them.
    pub load: Option<[f64; 3]>,
    /// Number of logical processors.
    pub cores: u32,
    /// Wall clock time in seconds since the Unix epoch.
    pub now: u64,
    /// Boot time in seconds since the Unix epoch.
    pub booted: Option<u64>,
    /// All processes.
    pub processes: Vec<Process>,
}

struct Previous {
    at: Duration,
    now: u64,
    ticks: Option<CpuTicks>,
    cpu_times: HashMap<ProcessKey, Duration>,
}

/// Remembers the previous snapshot and derives shares from the difference.
///
/// # Example
///
/// ```rust
/// use std::time::Duration;
/// use system_monitor::sample::{Snapshot, Tracker};
///
/// let mut tracker = Tracker::default();
/// let first = tracker.derive(Snapshot::default(), Duration::ZERO);
/// assert_eq!(first.cpu, None, "one sample has no rate");
/// ```
#[derive(Default)]
pub struct Tracker {
    previous: Option<Previous>,
}

impl Tracker {
    /// Turns a snapshot into a reading. `at` must not run backwards.
    ///
    /// # Example
    ///
    /// ```rust
    /// use std::time::Duration;
    /// use system_monitor::sample::{CpuTicks, Snapshot, Tracker};
    ///
    /// let sample = |busy, total| Snapshot {
    ///     ticks: Some(CpuTicks { busy, total }),
    ///     ..Snapshot::default()
    /// };
    /// let mut tracker = Tracker::default();
    /// tracker.derive(sample(0, 0), Duration::ZERO);
    /// let reading = tracker.derive(sample(25, 100), Duration::from_secs(1));
    /// assert_eq!(reading.cpu, Some(25.0));
    /// ```
    pub fn derive(&mut self, snapshot: Snapshot, at: Duration) -> Reading {
        let previous = self.previous.take();
        let elapsed = previous
            .as_ref()
            .map(|previous| at.saturating_sub(previous.at).as_secs_f64())
            .filter(|elapsed| *elapsed > 0.0);
        let mut used = 0.0;
        let processes: Vec<Process> = snapshot
            .processes
            .into_iter()
            .map(|info| {
                let delta = previous.as_ref().and_then(|previous| {
                    match previous.cpu_times.get(&info.key) {
                        Some(before) => Some(info.cpu_time.saturating_sub(*before)),
                        // It started after the previous sample, so all of its
                        // time belongs to this interval.
                        None => info
                            .started
                            .is_some_and(|started| started > previous.now)
                            .then_some(info.cpu_time),
                    }
                });
                let cpu = delta.zip(elapsed).map(|(delta, elapsed)| {
                    used += delta.as_secs_f64();
                    (delta.as_secs_f64() / elapsed * 100.0) as f32
                });
                Process { info, cpu }
            })
            .collect();
        let cpu = previous
            .as_ref()
            .zip(elapsed)
            .and_then(|(previous, elapsed)| {
                let share = match (previous.ticks, snapshot.ticks) {
                    (Some(before), Some(after)) => {
                        let total = after.total.checked_sub(before.total)?;
                        let busy = after.busy.saturating_sub(before.busy);
                        (total > 0).then_some(busy as f64 / total as f64)?
                    }
                    _ => used / (elapsed * f64::from(snapshot.cores.max(1))),
                };
                Some((share * 100.0).clamp(0.0, 100.0) as f32)
            });
        self.previous = Some(Previous {
            at,
            now: snapshot.now,
            ticks: snapshot.ticks,
            cpu_times: processes
                .iter()
                .map(|process| (process.info.key, process.info.cpu_time))
                .collect(),
        });
        Reading {
            at,
            gap: false,
            cpu,
            memory: snapshot.memory,
            load: snapshot.load,
            cores: snapshot.cores,
            now: snapshot.now,
            booted: snapshot.booted,
            processes,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn process(pid: u32, millis: u64, started: u64) -> ProcessInfo {
        ProcessInfo {
            key: ProcessKey {
                pid,
                start: started,
            },
            cpu_time: Duration::from_millis(millis),
            started: Some(started),
            ..ProcessInfo::default()
        }
    }

    fn snapshot(now: u64, processes: Vec<ProcessInfo>) -> Snapshot {
        Snapshot {
            processes,
            cores: 4,
            now,
            ..Snapshot::default()
        }
    }

    #[test]
    fn shares_come_from_the_difference_of_cpu_times() {
        let mut tracker = Tracker::default();
        let first = tracker.derive(
            snapshot(100, vec![process(10, 5_000, 50), process(11, 100, 60)]),
            Duration::from_secs(1),
        );
        assert_eq!(first.cpu, None);
        assert!(first.processes.iter().all(|process| process.cpu.is_none()));

        let second = tracker.derive(
            snapshot(102, vec![process(10, 8_000, 50), process(11, 100, 60)]),
            Duration::from_secs(3),
        );
        assert_eq!(second.processes[0].cpu, Some(150.0));
        assert_eq!(second.processes[1].cpu, Some(0.0));
        // Three CPU seconds in two seconds on four processors.
        assert_eq!(second.cpu, Some(37.5));
    }

    #[test]
    fn a_reused_pid_is_a_new_process() {
        let mut tracker = Tracker::default();
        tracker.derive(snapshot(100, vec![process(10, 90_000, 50)]), Duration::ZERO);
        let reading = tracker.derive(
            snapshot(102, vec![process(10, 500, 101)]),
            Duration::from_secs(2),
        );
        assert_eq!(reading.processes[0].cpu, Some(25.0));
    }

    #[test]
    fn an_older_process_seen_first_has_no_share_yet() {
        let mut tracker = Tracker::default();
        tracker.derive(snapshot(100, Vec::new()), Duration::ZERO);
        let reading = tracker.derive(
            snapshot(102, vec![process(10, 90_000, 50)]),
            Duration::from_secs(2),
        );
        assert_eq!(reading.processes[0].cpu, None);
        assert_eq!(reading.cpu, Some(0.0));
    }

    #[test]
    fn machine_ticks_win_over_process_times() {
        let mut tracker = Tracker::default();
        let ticks = |busy, total| Snapshot {
            ticks: Some(CpuTicks { busy, total }),
            cores: 1,
            ..Snapshot::default()
        };
        tracker.derive(ticks(100, 1_000), Duration::ZERO);
        assert_eq!(
            tracker
                .derive(ticks(150, 1_200), Duration::from_secs(2))
                .cpu,
            Some(25.0)
        );
        // Counters that stand still give no value instead of a division by zero.
        assert_eq!(
            tracker
                .derive(ticks(150, 1_200), Duration::from_secs(4))
                .cpu,
            None
        );
    }
}
