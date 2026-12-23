//! Windows: one PowerShell script over `Get-CimInstance`, and `taskkill`.
//!
//! The script prints tab separated records and contains no double quotes, so
//! it survives the quoting of the Windows command line. Windows reports no
//! load average, and the owner of a process would need one call per process,
//! so both are left empty.

use std::time::Duration;

use super::command;
use super::{
    Memory, ProcessInfo, ProcessKey, ProcessState, SampleError, Sampler, SignalError, Snapshot,
    Termination, unix_now,
};

/// Prints `O` (system), `C` (processors), `W` (page files) and `P` (process)
/// records.
const SAMPLE_SCRIPT: &str = "\
$ErrorActionPreference = 'Stop'; \
[Console]::OutputEncoding = [Text.Encoding]::UTF8; \
$t = [string][char]9; \
$os = Get-CimInstance Win32_OperatingSystem; \
@('O', $os.TotalVisibleMemorySize, $os.FreePhysicalMemory, $os.LastBootUpTime.ToFileTimeUtc()) -join $t; \
@('C', (Get-CimInstance Win32_ComputerSystem).NumberOfLogicalProcessors) -join $t; \
Get-CimInstance Win32_PageFileUsage | ForEach-Object { @('W', $_.AllocatedBaseSize, $_.CurrentUsage) -join $t }; \
Get-CimInstance Win32_Process | ForEach-Object { \
$c = 0; if ($_.CreationDate) { $c = $_.CreationDate.ToFileTimeUtc() }; \
@('P', $_.ProcessId, $_.ParentProcessId, $_.WorkingSetSize, ($_.KernelModeTime + $_.UserModeTime), $c, $_.ThreadCount, $_.Name, $_.ExecutablePath) -join $t }";

/// `FILETIME` of 1970-01-01, in units of 100 ns since 1601.
const UNIX_EPOCH_FILETIME: u64 = 116_444_736_000_000_000;

/// Reads the machine through PowerShell.
///
/// # Example
///
/// ```rust,no_run
/// use system_monitor::sample::Sampler;
/// use system_monitor::sample::windows::WindowsSampler;
///
/// let snapshot = WindowsSampler::new().sample()?;
/// assert!(snapshot.load.is_none());
/// # Ok::<(), system_monitor::sample::SampleError>(())
/// ```
pub struct WindowsSampler {
    powershell: String,
    taskkill: String,
}

impl WindowsSampler {
    /// A sampler for the running system. Both tools are addressed below
    /// `%SystemRoot%`.
    ///
    /// # Example
    ///
    /// ```rust
    /// let sampler = system_monitor::sample::windows::WindowsSampler::new();
    /// ```
    pub fn new() -> Self {
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| String::from(r"C:\Windows"));
        Self {
            powershell: format!(r"{root}\System32\WindowsPowerShell\v1.0\powershell.exe"),
            taskkill: format!(r"{root}\System32\taskkill.exe"),
        }
    }

    fn powershell(&self, script: &str) -> Result<command::Output, SampleError> {
        command::output(
            &self.powershell,
            &["-NoProfile", "-NonInteractive", "-Command", script],
        )
    }
}

impl Default for WindowsSampler {
    fn default() -> Self {
        Self::new()
    }
}

impl Sampler for WindowsSampler {
    fn sample(&mut self) -> Result<Snapshot, SampleError> {
        let output = self.powershell(SAMPLE_SCRIPT)?;
        let mut snapshot = parse_sample(&output.stdout)
            .ok_or_else(|| SampleError(String::from("Unexpected output of PowerShell")))?;
        snapshot
            .processes
            .retain(|process| process.key.pid != output.pid);
        snapshot.now = unix_now();
        Ok(snapshot)
    }

    fn start_of(&mut self, pid: u32) -> Result<Option<u64>, SampleError> {
        // Only a number is put into the script.
        let script = format!(
            "$ErrorActionPreference = 'Stop'; \
             $p = Get-CimInstance Win32_Process -Filter 'ProcessId = {pid}'; \
             if ($p) {{ if ($p.CreationDate) {{ $p.CreationDate.ToFileTimeUtc() }} else {{ 0 }} }}"
        );
        let output = self.powershell(&script)?;
        let line = output.stdout.trim();
        if line.is_empty() {
            return Ok(None);
        }
        line.parse()
            .map(Some)
            .map_err(|_| SampleError(format!("Unexpected start time: {line}")))
    }

    fn command_line(&mut self, pid: u32) -> Result<Option<String>, SampleError> {
        let script = format!(
            "[Console]::OutputEncoding = [Text.Encoding]::UTF8; \
             (Get-CimInstance Win32_Process -Filter 'ProcessId = {pid}').CommandLine"
        );
        let output = self.powershell(&script)?;
        let line = output.stdout.trim();
        Ok((!line.is_empty()).then(|| line.to_owned()))
    }

    fn signal(&mut self, pid: u32, how: Termination) -> Result<(), SignalError> {
        if pid <= 1 {
            return Err(SignalError::Refused(i64::from(pid)));
        }
        let target = pid.to_string();
        let mut arguments = vec!["/PID", target.as_str()];
        if how == Termination::Force {
            arguments.push("/F");
        }
        let output = command::run(&self.taskkill, &arguments)
            .map_err(|error| SignalError::Failed(format!("Could not run taskkill: {error}")))?;
        if output.success {
            Ok(())
        } else {
            Err(classify(pid, &output.stderr))
        }
    }
}

/// Turns the message of `taskkill` into a reason. Other display languages keep
/// the message of the system.
fn classify(pid: u32, stderr: &str) -> SignalError {
    if stderr.contains("Access is denied") {
        SignalError::Denied(pid)
    } else if stderr.contains("not found") {
        SignalError::Gone(pid)
    } else if stderr.contains("can only be terminated forcefully") {
        SignalError::Failed(String::from(
            "Windows cannot ask this process to quit. Use Force quit.",
        ))
    } else {
        SignalError::Failed(format!("taskkill failed: {}", stderr.trim()))
    }
}

/// Parses the records of [`SAMPLE_SCRIPT`].
fn parse_sample(text: &str) -> Option<Snapshot> {
    let mut snapshot = Snapshot::default();
    let mut has_memory = false;
    for line in text.lines() {
        let fields: Vec<&str> = line.trim_end_matches('\r').split('\t').collect();
        let number = |index: usize| fields.get(index)?.parse::<u64>().ok();
        match fields[0] {
            "O" => {
                let total = number(1)? * 1024;
                snapshot.memory.total = total;
                snapshot.memory.used = total.saturating_sub(number(2)? * 1024);
                snapshot.booted = number(3).and_then(unix_seconds);
                has_memory = true;
            }
            "C" => snapshot.cores = u32::try_from(number(1)?).ok()?,
            "W" => {
                // Page files are reported in MiB.
                add_swap(&mut snapshot.memory, number(1)?, number(2)?);
            }
            "P" => snapshot.processes.extend(parse_process(&fields)),
            _ => {}
        }
    }
    (has_memory && snapshot.cores > 0 && !snapshot.processes.is_empty()).then_some(snapshot)
}

fn add_swap(memory: &mut Memory, total_mib: u64, used_mib: u64) {
    memory.swap_total += total_mib * 1024 * 1024;
    memory.swap_used += used_mib * 1024 * 1024;
}

fn unix_seconds(filetime: u64) -> Option<u64> {
    Some(filetime.checked_sub(UNIX_EPOCH_FILETIME)? / 10_000_000)
}

/// One `P` record. PID 0 is the idle process, not a real one.
fn parse_process(fields: &[&str]) -> Option<ProcessInfo> {
    let number = |index: usize| fields.get(index)?.parse::<u64>().ok();
    let pid = u32::try_from(number(1)?).ok()?;
    if pid == 0 {
        return None;
    }
    let created = number(5)?;
    let name = *fields.get(7)?;
    Some(ProcessInfo {
        key: ProcessKey {
            pid,
            start: created,
        },
        parent: u32::try_from(number(2)?).ok()?,
        user: String::new(),
        name: name.to_owned(),
        path: fields.get(8).copied().unwrap_or_default().to_owned(),
        state: ProcessState::Unknown,
        memory: number(3)?,
        cpu_time: Duration::from_nanos(number(4)?.saturating_mul(100)),
        threads: number(6).and_then(|threads| u32::try_from(threads).ok()),
        started: unix_seconds(created),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Written after the record format of the script; no Windows host was
    /// available to record it.
    const SAMPLE: &str = include_str!("../../tests/fixtures/windows/sample.txt");

    #[test]
    fn reads_the_records_of_the_script() {
        let snapshot = parse_sample(SAMPLE).expect("sample");
        assert_eq!(snapshot.cores, 16);
        assert_eq!(snapshot.load, None);
        assert_eq!(snapshot.ticks, None);
        assert_eq!(snapshot.memory.total, 33_334_712 * 1024);
        assert_eq!(snapshot.memory.used, (33_334_712 - 18_211_004) * 1024);
        assert_eq!(snapshot.memory.swap_total, 4864 * 1024 * 1024);
        assert_eq!(snapshot.memory.swap_used, 212 * 1024 * 1024);
        assert_eq!(snapshot.booted, Some(1_797_926_400));

        let pids: Vec<u32> = snapshot.processes.iter().map(|p| p.key.pid).collect();
        assert_eq!(pids, [4, 912, 5120], "the idle process is left out");
        let shell = &snapshot.processes[2];
        assert_eq!(shell.name, "explorer.exe");
        assert_eq!(shell.path, r"C:\Windows\explorer.exe");
        assert_eq!(shell.parent, 912);
        assert_eq!(shell.memory, 180_355_072);
        assert_eq!(shell.cpu_time, Duration::from_millis(42_500));
        assert_eq!(shell.threads, Some(96));
        assert_eq!(shell.started, Some(1_797_926_460));
    }

    #[test]
    fn incomplete_output_is_rejected() {
        assert!(parse_sample("").is_none());
        assert!(parse_sample("C\t8\n").is_none());
    }

    #[test]
    fn the_script_needs_no_double_quotes() {
        assert!(!SAMPLE_SCRIPT.contains('"'));
    }

    #[test]
    fn messages_of_taskkill_become_reasons() {
        let denied =
            "ERROR: The process with PID 4 could not be terminated.\r\nReason: Access is denied.";
        assert_eq!(classify(4, denied), SignalError::Denied(4));
        let gone = "ERROR: The process \"99\" not found.";
        assert_eq!(classify(99, gone), SignalError::Gone(99));
        let forced = "Reason: This process can only be terminated forcefully (with /F option).";
        assert!(classify(7, forced).to_string().contains("Force quit"));
    }
}
