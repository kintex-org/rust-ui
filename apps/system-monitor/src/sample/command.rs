//! Running a system tool with an argument list, never through a shell.

use std::io;
use std::process::{Command, Stdio};

/// The result of one tool run.
pub(super) struct Output {
    /// PID of the tool, so a sample can leave itself out.
    pub(super) pid: u32,
    /// Whether the tool exited successfully.
    pub(super) success: bool,
    /// Standard output.
    pub(super) stdout: String,
    /// Standard error.
    pub(super) stderr: String,
}

/// Runs `program` with `args` in the C locale and UTC, so numbers and dates
/// have one format.
pub(super) fn run(program: &str, args: &[&str]) -> io::Result<Output> {
    let mut command = Command::new(program);
    command
        .args(args)
        .env("LC_ALL", "C")
        .env("TZ", "UTC0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        /// Keeps a console window from flashing up for every sample.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let child = command.spawn()?;
    let pid = child.id();
    let output = child.wait_with_output()?;
    Ok(Output {
        pid,
        success: output.status.success(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    })
}

/// Like [`run`], with a failed start or a failed exit as a sample error.
pub(super) fn output(program: &str, args: &[&str]) -> Result<Output, super::SampleError> {
    let output = run(program, args)
        .map_err(|error| super::SampleError(format!("Could not run {program}: {error}")))?;
    if output.success {
        Ok(output)
    } else {
        let reason = output.stderr.lines().next().unwrap_or("no message");
        Err(super::SampleError(format!("{program} failed: {reason}")))
    }
}
