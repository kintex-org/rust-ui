//! Signals on Linux and macOS through `/bin/kill`, which keeps the app free of
//! `unsafe` system calls.

use super::command;
use super::{SignalError, Termination};

/// Sends `SIGTERM` or `SIGKILL` to one process.
pub(super) fn signal(pid: u32, how: Termination) -> Result<(), SignalError> {
    // `kill` gives 0 and negative numbers a group meaning.
    if pid <= 1 || i32::try_from(pid).is_err() {
        return Err(SignalError::Refused(i64::from(pid)));
    }
    let name = match how {
        Termination::Quit => "-TERM",
        Termination::Force => "-KILL",
    };
    let target = pid.to_string();
    let output = command::run("/bin/kill", &[name, &target])
        .map_err(|error| SignalError::Failed(format!("Could not run /bin/kill: {error}")))?;
    if output.success {
        Ok(())
    } else {
        Err(classify(pid, &output.stderr))
    }
}

/// Turns the message of `kill` into a reason.
fn classify(pid: u32, stderr: &str) -> SignalError {
    let lower = stderr.to_ascii_lowercase();
    if lower.contains("not permitted") || lower.contains("permission denied") {
        SignalError::Denied(pid)
    } else if lower.contains("no such process") {
        SignalError::Gone(pid)
    } else {
        SignalError::Failed(format!("kill failed: {}", stderr.trim()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_of_kill_become_reasons() {
        // Recorded on macOS and on Linux (BusyBox and util-linux).
        for message in [
            "kill: 340: Operation not permitted\n",
            "kill: (340): Operation not permitted\n",
            "kill: can't kill pid 340: Operation not permitted\n",
        ] {
            assert_eq!(classify(340, message), SignalError::Denied(340));
        }
        assert_eq!(
            classify(9, "kill: 9: No such process\n"),
            SignalError::Gone(9)
        );
        assert!(matches!(classify(9, "boom"), SignalError::Failed(_)));
    }

    #[test]
    fn group_targets_are_refused_before_kill_runs() {
        for pid in [0, 1, u32::MAX] {
            assert_eq!(
                signal(pid, Termination::Force),
                Err(SignalError::Refused(i64::from(pid)))
            );
        }
    }
}
