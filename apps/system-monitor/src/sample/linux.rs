//! Linux: everything comes from `/proc`.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::PathBuf;
use std::time::Duration;

use super::{
    CpuTicks, Memory, ProcessInfo, ProcessKey, ProcessState, SampleError, Sampler, SignalError,
    Snapshot, Termination, command, unix, unix_now,
};

/// Clock ticks per second of every common kernel, when `getconf` is missing.
const DEFAULT_TICKS: u64 = 100;

/// Longest name the kernel keeps in `comm`; longer names are cut off.
const COMM_LIMIT: usize = 15;

/// Reads processes, CPU, memory and load from `/proc`.
///
/// # Example
///
/// ```rust,no_run
/// use system_monitor::sample::Sampler;
/// use system_monitor::sample::linux::LinuxSampler;
///
/// let snapshot = LinuxSampler::new().sample()?;
/// assert!(snapshot.load.is_some());
/// # Ok::<(), system_monitor::sample::SampleError>(())
/// ```
pub struct LinuxSampler {
    root: PathBuf,
    ticks: u64,
    users: HashMap<u32, String>,
}

impl LinuxSampler {
    /// A sampler for the running system.
    ///
    /// # Example
    ///
    /// ```rust,no_run
    /// let sampler = system_monitor::sample::linux::LinuxSampler::new();
    /// ```
    pub fn new() -> Self {
        let ticks = command::run("/usr/bin/getconf", &["CLK_TCK"])
            .ok()
            .and_then(|output| output.stdout.trim().parse().ok())
            .filter(|ticks| *ticks > 0)
            .unwrap_or(DEFAULT_TICKS);
        let passwd = fs::read_to_string("/etc/passwd").unwrap_or_default();
        Self::with_root("/proc", ticks, &passwd)
    }

    /// A sampler over a copy of `/proc`, with the clock tick rate and the
    /// content of `/etc/passwd` of that system.
    ///
    /// # Example
    ///
    /// ```rust
    /// use system_monitor::sample::Sampler;
    /// use system_monitor::sample::linux::LinuxSampler;
    ///
    /// let mut sampler = LinuxSampler::with_root("/no/such/proc", 100, "");
    /// assert!(sampler.sample().is_err());
    /// ```
    pub fn with_root(root: impl Into<PathBuf>, ticks: u64, passwd: &str) -> Self {
        Self {
            root: root.into(),
            ticks: ticks.max(1),
            users: parse_passwd(passwd),
        }
    }

    fn read(&self, name: &str) -> Result<String, SampleError> {
        let path = self.root.join(name);
        fs::read_to_string(&path)
            .map_err(|error| SampleError(format!("Could not read {}: {error}", path.display())))
    }

    /// The raw bytes of one file of one process. A process may exit at any
    /// moment, so a failure only means that it is gone or hidden.
    fn process_file(&self, pid: u32, name: &str) -> io::Result<Vec<u8>> {
        fs::read(self.root.join(pid.to_string()).join(name))
    }

    fn process(&self, pid: u32, booted: Option<u64>) -> Option<ProcessInfo> {
        let stat = self.process_file(pid, "stat").ok()?;
        let stat = parse_stat(&String::from_utf8_lossy(&stat))?;
        let status = self
            .process_file(pid, "status")
            .map(|bytes| parse_status(&String::from_utf8_lossy(&bytes)))
            .unwrap_or_default();
        let arguments = self
            .process_file(pid, "cmdline")
            .map(|bytes| parse_command_line(&bytes))
            .unwrap_or_default();
        let user = status.uid.map_or_else(String::new, |uid| {
            self.users
                .get(&uid)
                .cloned()
                .unwrap_or_else(|| uid.to_string())
        });
        let name = program_name(&stat.comm, arguments.first().map(String::as_str));
        Some(ProcessInfo {
            key: ProcessKey {
                pid,
                start: stat.start,
            },
            parent: stat.parent,
            user,
            name,
            path: arguments.join(" "),
            state: stat.state,
            memory: status.resident,
            cpu_time: Duration::from_secs_f64(stat.cpu_ticks as f64 / self.ticks as f64),
            threads: Some(stat.threads),
            started: booted.map(|booted| booted + stat.start / self.ticks),
        })
    }
}

impl Default for LinuxSampler {
    fn default() -> Self {
        Self::new()
    }
}

impl Sampler for LinuxSampler {
    fn sample(&mut self) -> Result<Snapshot, SampleError> {
        let machine = parse_machine_stat(&self.read("stat")?)
            .ok_or_else(|| SampleError(String::from("/proc/stat has no CPU line")))?;
        let memory = parse_meminfo(&self.read("meminfo")?)
            .ok_or_else(|| SampleError(String::from("/proc/meminfo has no MemTotal")))?;
        let load = parse_loadavg(&self.read("loadavg")?);
        let entries = fs::read_dir(&self.root)
            .map_err(|error| SampleError(format!("Could not list processes: {error}")))?;
        let processes = entries
            .filter_map(Result::ok)
            .filter_map(|entry| entry.file_name().to_str()?.parse::<u32>().ok())
            .filter_map(|pid| self.process(pid, machine.booted))
            .collect();
        Ok(Snapshot {
            processes,
            memory,
            load,
            cores: machine.cores,
            ticks: Some(machine.ticks),
            now: unix_now(),
            booted: machine.booted,
        })
    }

    fn start_of(&mut self, pid: u32) -> Result<Option<u64>, SampleError> {
        match self.process_file(pid, "stat") {
            Ok(bytes) => parse_stat(&String::from_utf8_lossy(&bytes))
                .map(|stat| Some(stat.start))
                .ok_or_else(|| SampleError(format!("Unexpected /proc/{pid}/stat"))),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(SampleError(format!(
                "Could not read /proc/{pid}/stat: {error}"
            ))),
        }
    }

    fn command_line(&mut self, pid: u32) -> Result<Option<String>, SampleError> {
        Ok(self
            .process_file(pid, "cmdline")
            .ok()
            .map(|bytes| parse_command_line(&bytes).join(" "))
            .filter(|line| !line.is_empty()))
    }

    fn signal(&mut self, pid: u32, how: Termination) -> Result<(), SignalError> {
        unix::signal(pid, how)
    }
}

struct Machine {
    ticks: CpuTicks,
    cores: u32,
    booted: Option<u64>,
}

/// Parses `/proc/stat`. Guest time is part of user time and is not added
/// again; waiting for I/O counts as idle.
fn parse_machine_stat(text: &str) -> Option<Machine> {
    let mut ticks = None;
    let mut cores = 0;
    let mut booted = None;
    for line in text.lines() {
        let mut fields = line.split_whitespace();
        match fields.next() {
            Some("cpu") => {
                let values: Vec<u64> = fields
                    .take(8)
                    .map_while(|field| field.parse().ok())
                    .collect();
                if values.len() < 4 {
                    return None;
                }
                let total: u64 = values.iter().sum();
                let idle = values[3] + values.get(4).copied().unwrap_or(0);
                ticks = Some(CpuTicks {
                    busy: total.saturating_sub(idle),
                    total,
                });
            }
            Some("btime") => booted = fields.next().and_then(|value| value.parse().ok()),
            Some(name) if name.starts_with("cpu") => cores += 1,
            _ => {}
        }
    }
    Some(Machine {
        ticks: ticks?,
        cores: u32::max(cores, 1),
        booted,
    })
}

/// Parses `/proc/meminfo`. `MemAvailable` already accounts for droppable
/// caches.
fn parse_meminfo(text: &str) -> Option<Memory> {
    let value = |key: &str| {
        text.lines().find_map(|line| {
            let rest = line.strip_prefix(key)?.strip_prefix(':')?;
            let kilobytes: u64 = rest.split_whitespace().next()?.parse().ok()?;
            Some(kilobytes * 1024)
        })
    };
    let total = value("MemTotal")?;
    let available = value("MemAvailable").or_else(|| value("MemFree"))?;
    let swap_total = value("SwapTotal").unwrap_or(0);
    Some(Memory {
        total,
        used: total.saturating_sub(available),
        swap_total,
        swap_used: swap_total.saturating_sub(value("SwapFree").unwrap_or(0)),
    })
}

fn parse_loadavg(text: &str) -> Option<[f64; 3]> {
    let mut fields = text.split_whitespace();
    let mut next = || fields.next()?.parse().ok();
    Some([next()?, next()?, next()?])
}

#[derive(Debug, PartialEq)]
struct Stat {
    comm: String,
    state: ProcessState,
    parent: u32,
    cpu_ticks: u64,
    threads: u32,
    start: u64,
}

/// Parses `/proc/<pid>/stat`. The name sits in parentheses and may itself
/// contain spaces and parentheses, so it ends at the last one.
fn parse_stat(text: &str) -> Option<Stat> {
    let open = text.find('(')?;
    let close = text.rfind(')')?;
    let comm = text.get(open + 1..close)?.to_owned();
    let fields: Vec<&str> = text.get(close + 1..)?.split_whitespace().collect();
    let number = |index: usize| fields.get(index)?.parse::<u64>().ok();
    Some(Stat {
        comm,
        state: ProcessState::from_letter(fields.first()?.chars().next()?),
        parent: u32::try_from(number(1)?).ok()?,
        cpu_ticks: number(11)? + number(12)?,
        threads: u32::try_from(number(17)?).ok()?,
        start: number(19)?,
    })
}

#[derive(Debug, Default, PartialEq)]
struct Status {
    uid: Option<u32>,
    resident: u64,
}

/// Parses the real user ID and the resident size from `/proc/<pid>/status`.
/// Kernel threads have no resident size.
fn parse_status(text: &str) -> Status {
    let first = |key: &str| {
        text.lines()
            .find_map(|line| line.strip_prefix(key))
            .and_then(|rest| rest.split_whitespace().next())
    };
    Status {
        uid: first("Uid:").and_then(|value| value.parse().ok()),
        resident: first("VmRSS:")
            .and_then(|value| value.parse::<u64>().ok())
            .map_or(0, |kilobytes| kilobytes * 1024),
    }
}

/// Splits the NUL separated arguments of `/proc/<pid>/cmdline`.
fn parse_command_line(bytes: &[u8]) -> Vec<String> {
    bytes
        .split(|byte| *byte == 0)
        .filter(|part| !part.is_empty())
        .map(|part| String::from_utf8_lossy(part).replace(char::is_control, " "))
        .collect()
}

fn parse_passwd(text: &str) -> HashMap<u32, String> {
    text.lines()
        .filter_map(|line| {
            let mut fields = line.split(':');
            let name = fields.next()?;
            let uid = fields.nth(1)?.parse().ok()?;
            Some((uid, name.to_owned()))
        })
        .collect()
}

/// The name of a process. `comm` is cut off after 15 characters; the program
/// path often has the rest.
fn program_name(comm: &str, argument: Option<&str>) -> String {
    let full = argument
        .and_then(|argument| argument.rsplit('/').next())
        .filter(|name| comm.len() >= COMM_LIMIT && name.starts_with(comm));
    full.unwrap_or(comm).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> LinuxSampler {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/linux/proc");
        let passwd = include_str!("../../tests/fixtures/linux/passwd");
        LinuxSampler::with_root(root, 100, passwd)
    }

    #[test]
    fn reads_a_recorded_proc_tree() {
        let snapshot = fixture().sample().expect("fixture");
        assert_eq!(snapshot.cores, 4);
        assert_eq!(snapshot.booted, Some(1_798_009_943));
        assert_eq!(
            snapshot.ticks,
            Some(CpuTicks {
                busy: 9196 + 14_977 + 6342,
                total: 9196 + 14_977 + 5_433_392 + 1053 + 6342,
            })
        );
        assert_eq!(snapshot.load, Some([0.00, 0.00, 0.00]));
        assert_eq!(snapshot.memory.total, 14_377_460 * 1024);
        assert_eq!(snapshot.memory.used, (14_377_460 - 2_866_932) * 1024);
        assert_eq!(snapshot.memory.swap_total, 1_048_572 * 1024);
        assert_eq!(snapshot.memory.swap_used, 0);

        let mut processes = snapshot.processes;
        processes.sort_by_key(|process| process.key.pid);
        let pids: Vec<u32> = processes.iter().map(|process| process.key.pid).collect();
        assert_eq!(pids, [1, 2, 3, 5]);
        let odd = &processes[1];
        assert_eq!(odd.name, "tmux: client (x");
        assert_eq!(odd.parent, 1);
        assert_eq!(odd.user, "root");
        assert_eq!(odd.state, ProcessState::Sleeping);
        assert_eq!(odd.memory, 1032 * 1024);
        assert_eq!(odd.threads, Some(1));
        assert_eq!(odd.key.start, 1_365_709);
        assert_eq!(odd.started, Some(1_798_009_943 + 13_657));
        assert_eq!(processes[2].path, "sleep 30");
    }

    #[test]
    fn asks_one_process_for_identity_and_command_line() {
        let mut sampler = fixture();
        assert_eq!(sampler.start_of(3), Ok(Some(1_365_709)));
        assert_eq!(sampler.start_of(999_999), Ok(None));
        assert_eq!(sampler.command_line(3), Ok(Some(String::from("sleep 30"))));
        assert_eq!(sampler.command_line(999_999), Ok(None));
    }

    #[test]
    fn cpu_time_counts_user_and_system_ticks() {
        let stat =
            parse_stat("9 (a) R 1 9 9 0 -1 0 0 0 0 0 250 50 0 0 20 0 3 0 10 0 0").expect("stat");
        assert_eq!(stat.cpu_ticks, 300);
        assert_eq!(stat.threads, 3);
        assert_eq!(stat.state, ProcessState::Running);
    }

    #[test]
    fn cut_off_names_are_completed_from_the_program_path() {
        assert_eq!(
            program_name("systemd-journal", Some("/lib/systemd/systemd-journald")),
            "systemd-journald"
        );
        assert_eq!(program_name("sh", Some("/bin/shred")), "sh");
        assert_eq!(program_name("kworker/0:1", None), "kworker/0:1");
    }

    #[test]
    fn broken_files_are_rejected() {
        assert!(parse_machine_stat("intr 1 2 3").is_none());
        assert!(parse_meminfo("MemFree: 1 kB").is_none());
        assert!(parse_stat("no parentheses").is_none());
        assert!(parse_loadavg("0.5").is_none());
    }
}
