//! macOS: `ps`, `vm_stat` and `sysctl`, run by absolute path.
//!
//! Processor shares are not taken from `ps %cpu`, which is a long decaying
//! average. [`Tracker`](super::Tracker) derives them from the difference of
//! the cumulative CPU times between two samples.

use std::time::Duration;

use super::command;
use super::{
    Memory, ProcessInfo, ProcessKey, ProcessState, SampleError, Sampler, SignalError, Snapshot,
    Termination, unix, unix_now,
};

const PS: &str = "/bin/ps";
const VM_STAT: &str = "/usr/bin/vm_stat";
const SYSCTL: &str = "/usr/sbin/sysctl";

/// Columns of the process list. `comm` comes last because it contains spaces.
const PS_COLUMNS: &str = "pid=,ppid=,user=,state=,rss=,time=,lstart=,comm=";

/// The values asked from `sysctl`, printed one per line in this order.
const SYSCTL_NAMES: [&str; 5] = [
    "hw.memsize",
    "hw.logicalcpu",
    "vm.loadavg",
    "vm.swapusage",
    "kern.boottime",
];

/// Reads the machine with the command line tools that ship with macOS.
///
/// # Example
///
/// ```rust,no_run
/// use system_monitor::sample::Sampler;
/// use system_monitor::sample::macos::MacSampler;
///
/// let snapshot = MacSampler::new().sample()?;
/// assert!(snapshot.cores > 0);
/// # Ok::<(), system_monitor::sample::SampleError>(())
/// ```
#[derive(Default)]
pub struct MacSampler {
    _private: (),
}

impl MacSampler {
    /// A sampler for the running system.
    ///
    /// # Example
    ///
    /// ```rust
    /// let sampler = system_monitor::sample::macos::MacSampler::new();
    /// ```
    pub fn new() -> Self {
        Self::default()
    }
}

impl Sampler for MacSampler {
    fn sample(&mut self) -> Result<Snapshot, SampleError> {
        let mut arguments = vec!["-n"];
        arguments.extend(SYSCTL_NAMES);
        let system = command::output(SYSCTL, &arguments)?;
        let system = parse_sysctl(&system.stdout)
            .ok_or_else(|| SampleError(String::from("Unexpected output of sysctl")))?;
        let pages = command::output(VM_STAT, &[])?;
        let used = parse_vm_stat(&pages.stdout)
            .ok_or_else(|| SampleError(String::from("Unexpected output of vm_stat")))?;
        let list = command::output(PS, &["-axww", "-o", PS_COLUMNS])?;
        let processes: Vec<ProcessInfo> = list
            .stdout
            .lines()
            .filter_map(parse_process)
            // The list would otherwise contain the tool that printed it.
            .filter(|process| process.key.pid != list.pid)
            .collect();
        if processes.is_empty() {
            return Err(SampleError(String::from("ps listed no processes")));
        }
        Ok(Snapshot {
            processes,
            memory: Memory {
                total: system.memory,
                used: used.min(system.memory),
                swap_total: system.swap_total,
                swap_used: system.swap_used,
            },
            load: Some(system.load),
            cores: system.cores,
            ticks: None,
            now: unix_now(),
            booted: system.booted,
        })
    }

    fn start_of(&mut self, pid: u32) -> Result<Option<u64>, SampleError> {
        let pid = pid.to_string();
        let output = command::run(PS, &["-p", &pid, "-o", "lstart="])
            .map_err(|error| SampleError(format!("Could not run {PS}: {error}")))?;
        let line = output.stdout.trim();
        if line.is_empty() {
            // `ps` exits with 1 when no process matches.
            return Ok(None);
        }
        let fields: Vec<&str> = line.split_whitespace().collect();
        parse_start(&fields)
            .map(Some)
            .ok_or_else(|| SampleError(format!("Unexpected start time: {line}")))
    }

    fn command_line(&mut self, pid: u32) -> Result<Option<String>, SampleError> {
        let pid = pid.to_string();
        let output = command::run(PS, &["-ww", "-p", &pid, "-o", "args="])
            .map_err(|error| SampleError(format!("Could not run {PS}: {error}")))?;
        let line = output.stdout.trim();
        Ok((!line.is_empty()).then(|| line.to_owned()))
    }

    fn signal(&mut self, pid: u32, how: Termination) -> Result<(), SignalError> {
        unix::signal(pid, how)
    }
}

/// Splits off the next field and returns it with the rest of the line.
fn field(line: &str) -> Option<(&str, &str)> {
    let line = line.trim_start();
    if line.is_empty() {
        return None;
    }
    let end = line.find(char::is_whitespace).unwrap_or(line.len());
    Some(line.split_at(end))
}

/// Parses one line of the process list.
fn parse_process(line: &str) -> Option<ProcessInfo> {
    let (pid, rest) = field(line)?;
    let (parent, rest) = field(rest)?;
    let (user, rest) = field(rest)?;
    let (state, rest) = field(rest)?;
    let (resident, rest) = field(rest)?;
    let (cpu_time, mut rest) = field(rest)?;
    let mut start = [""; 5];
    for part in &mut start {
        let (value, after) = field(rest)?;
        *part = value;
        rest = after;
    }
    let started = parse_start(&start)?;
    let path = rest.trim();
    if path.is_empty() {
        return None;
    }
    let name = short_name(path);
    Some(ProcessInfo {
        key: ProcessKey {
            pid: pid.parse().ok()?,
            start: started,
        },
        parent: parent.parse().ok()?,
        user: user.to_owned(),
        name: name.to_owned(),
        path: path.to_owned(),
        state: ProcessState::from_letter(state.chars().next()?),
        memory: resident.parse::<u64>().ok()? * 1024,
        cpu_time: parse_cpu_time(cpu_time)?,
        threads: None,
        started: Some(started),
    })
}

/// The short name of a command as `ps` prints it.
///
/// Absolute and relative paths are cut to their base name, while process titles
/// such as `nginx: worker /srv` keep their slashes. `ps` puts the name in
/// parentheses when it cannot read a process.
fn short_name(command: &str) -> &str {
    let is_path = command
        .split_once('/')
        .is_some_and(|(head, _)| !head.contains([' ', ':']) || command.starts_with('/'));
    let name = if is_path {
        command.rsplit('/').next()
    } else {
        command
            .strip_prefix('(')
            .and_then(|rest| rest.strip_suffix(')'))
    };
    name.filter(|name| !name.is_empty()).unwrap_or(command)
}

/// Parses `[[days-]hours:]minutes:seconds[.fraction]`.
fn parse_cpu_time(text: &str) -> Option<Duration> {
    let (days, clock) = match text.split_once('-') {
        Some((days, clock)) => (days.parse::<u64>().ok()?, clock),
        None => (0, text),
    };
    let mut parts = clock.rsplit(':');
    let seconds: f64 = parts.next()?.replace(',', ".").parse().ok()?;
    let minutes: u64 = parts.next()?.parse().ok()?;
    let hours: u64 = match parts.next() {
        Some(hours) => hours.parse().ok()?,
        None => 0,
    };
    let whole = days * 86_400 + hours * 3600 + minutes * 60;
    Duration::try_from_secs_f64(seconds)
        .ok()
        .map(|rest| Duration::from_secs(whole) + rest)
}

/// Parses `lstart` in the C locale and UTC, such as
/// `Wed Dec 23 07:10:58 2026`, into seconds since the Unix epoch.
fn parse_start(fields: &[&str]) -> Option<u64> {
    let [_weekday, month, day, clock, year] = fields else {
        return None;
    };
    let month = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ]
    .iter()
    .position(|name| name == month)?;
    let mut clock = clock.split(':').map(|part| part.parse::<u64>().ok());
    let (hour, minute, second) = (clock.next()??, clock.next()??, clock.next()??);
    let days = days_from_epoch(year.parse().ok()?, month as u64 + 1, day.parse().ok()?)?;
    Some(days * 86_400 + hour * 3600 + minute * 60 + second)
}

/// Days between 1970-01-01 and a later date of the Gregorian calendar.
fn days_from_epoch(year: u64, month: u64, day: u64) -> Option<u64> {
    if year < 1970 {
        return None;
    }
    // Counting years from March puts the leap day at the end.
    let year = if month <= 2 { year - 1 } else { year };
    let era_year = year % 400;
    let march_month = (month + 9) % 12;
    let day_of_year = (153 * march_month + 2) / 5 + day.checked_sub(1)?;
    let day_of_era = era_year * 365 + era_year / 4 - era_year / 100 + day_of_year;
    (year / 400 * 146_097 + day_of_era).checked_sub(719_468)
}

/// Used memory in bytes the way Activity Monitor counts it: memory of apps
/// (anonymous pages that cannot be purged), wired and compressed memory.
fn parse_vm_stat(text: &str) -> Option<u64> {
    let page: u64 = text
        .lines()
        .next()?
        .split("page size of ")
        .nth(1)?
        .split_whitespace()
        .next()?
        .parse()
        .ok()?;
    let pages = |name: &str| -> Option<u64> {
        text.lines().find_map(|line| {
            line.strip_prefix(name)?
                .strip_prefix(':')?
                .trim()
                .trim_end_matches('.')
                .parse()
                .ok()
        })
    };
    let app = pages("Anonymous pages")?.saturating_sub(pages("Pages purgeable")?);
    let used = app + pages("Pages wired down")? + pages("Pages occupied by compressor")?;
    Some(used * page)
}

struct System {
    memory: u64,
    cores: u32,
    load: [f64; 3],
    swap_total: u64,
    swap_used: u64,
    booted: Option<u64>,
}

/// Parses the values of [`SYSCTL_NAMES`], one per line.
fn parse_sysctl(text: &str) -> Option<System> {
    let mut lines = text.lines();
    let memory = lines.next()?.trim().parse().ok()?;
    let cores = lines.next()?.trim().parse().ok()?;
    let mut load = lines
        .next()?
        .split_whitespace()
        .filter_map(|value| value.replace(',', ".").parse::<f64>().ok());
    let load = [load.next()?, load.next()?, load.next()?];
    let swap = lines.next()?;
    let booted = lines
        .next()
        .and_then(|line| line.split("sec = ").nth(1)?.split(',').next()?.parse().ok());
    Some(System {
        memory,
        cores,
        load,
        swap_total: parse_swap(swap, "total = ")?,
        swap_used: parse_swap(swap, "used = ")?,
        booted,
    })
}

/// Reads one size such as `used = 512.25M` from `vm.swapusage`.
fn parse_swap(line: &str, key: &str) -> Option<u64> {
    let value = line.split(key).nth(1)?.split_whitespace().next()?;
    let unit = value.chars().last()?;
    let factor = match unit {
        'K' => 1024.0,
        'M' => 1024.0 * 1024.0,
        'G' => 1024.0 * 1024.0 * 1024.0,
        _ => return None,
    };
    let number: f64 = value
        .trim_end_matches(unit)
        .replace(',', ".")
        .parse()
        .ok()?;
    Some((number * factor) as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PS_LIST: &str = include_str!("../../tests/fixtures/macos/ps.txt");
    const PAGES: &str = include_str!("../../tests/fixtures/macos/vm_stat.txt");
    const SYSTEM: &str = include_str!("../../tests/fixtures/macos/sysctl.txt");

    #[test]
    fn reads_a_recorded_process_list() {
        let processes: Vec<ProcessInfo> = PS_LIST.lines().filter_map(parse_process).collect();
        assert_eq!(
            processes.len(),
            PS_LIST.lines().count(),
            "every line parses"
        );

        let launchd = &processes[0];
        assert_eq!(launchd.key.pid, 1);
        assert_eq!(launchd.parent, 0);
        assert_eq!(launchd.user, "root");
        assert_eq!(launchd.name, "launchd");
        assert_eq!(launchd.path, "/sbin/launchd");
        assert_eq!(launchd.state, ProcessState::Sleeping);
        assert!(launchd.memory > 0);
        assert!(launchd.cpu_time > Duration::from_secs(1));

        let spaced = processes
            .iter()
            .find(|process| process.path.contains("Siri AI"))
            .expect("a path with spaces");
        assert_eq!(spaced.name, "Siri AI");
        assert_eq!(spaced.user, "alex");

        // A process that `ps` cannot read has its name in parentheses.
        let hidden = processes.last().expect("lines");
        assert_eq!(hidden.name, "git");
        assert_eq!(hidden.state, ProcessState::Running);
    }

    #[test]
    fn process_titles_keep_their_slashes() {
        let line = "9 1 alex S 10 0:00.00 Wed Dec 23 07:10:58 2026 nginx: worker /srv";
        let process = parse_process(line).expect("line");
        assert_eq!(process.name, "nginx: worker /srv");
    }

    #[test]
    fn relative_paths_are_cut_to_their_base_name() {
        let line = "9 1 alex S 10 0:00.00 Wed Dec 23 07:10:58 2026 ./externals/node24/bin/node";
        let process = parse_process(line).expect("line");
        assert_eq!(process.name, "node");
        assert_eq!(process.path, "./externals/node24/bin/node");

        assert_eq!(short_name("target/debug/My Tool"), "My Tool");
        assert_eq!(short_name("(sd-pam)"), "sd-pam");
        assert_eq!(short_name("()"), "()");
    }

    #[test]
    fn counts_used_memory_like_activity_monitor() {
        let used = parse_vm_stat(PAGES).expect("vm_stat");
        assert_eq!(used, (680_041 - 2_470 + 191_525 + 215_264) * 16_384);
    }

    #[test]
    fn reads_recorded_system_values() {
        let system = parse_sysctl(SYSTEM).expect("sysctl");
        assert_eq!(system.memory, 34_359_738_368);
        assert_eq!(system.cores, 12);
        assert_eq!(system.load, [30.60, 21.95, 21.87]);
        assert_eq!((system.swap_total, system.swap_used), (0, 0));
        assert_eq!(system.booted, Some(1_798_009_856));
        assert_eq!(parse_swap("used = 512.25M", "used = "), Some(537_133_056));
    }

    #[test]
    fn parses_every_form_of_cpu_time() {
        assert_eq!(parse_cpu_time("0:00.14"), Some(Duration::from_millis(140)));
        assert_eq!(
            parse_cpu_time("1726:05.00"),
            Some(Duration::from_secs(1726 * 60 + 5))
        );
        assert_eq!(
            parse_cpu_time("1-02:03:04"),
            Some(Duration::from_secs(86_400 + 2 * 3600 + 3 * 60 + 4))
        );
        assert_eq!(parse_cpu_time("junk"), None);
    }

    #[test]
    fn start_times_count_from_the_unix_epoch() {
        let at = |text: &str| parse_start(&text.split_whitespace().collect::<Vec<_>>());
        assert_eq!(at("Thu Jan 1 00:00:00 1970"), Some(0));
        assert_eq!(at("Tue Feb 29 12:00:00 2000"), Some(951_825_600));
        // `kern.boottime` of the recording: 1798009856.
        assert_eq!(at("Wed Dec 23 07:10:56 2026"), Some(1_798_009_856));
        assert_eq!(at("Wed Foo 23 07:10:56 2026"), None);
    }
}
