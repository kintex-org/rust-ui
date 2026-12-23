//! Quit and force quit against the real system.
//!
//! Every signal in this file goes to a child process the test started itself.
#![cfg(unix)]

use std::os::unix::process::ExitStatusExt;
use std::process::{Child, Command};

use system_monitor::sample::{
    ProcessKey, Sampler, SignalError, Termination, end_process, platform_sampler,
};

/// A `sleep` that is killed when the test ends, whatever happens.
struct Sleeper(Child);

impl Sleeper {
    fn new() -> Self {
        let child = Command::new("/bin/sleep")
            .arg("60")
            .spawn()
            .expect("start /bin/sleep");
        Self(child)
    }

    /// The identity of this child as the sampler lists it.
    fn key(&self, sampler: &mut dyn Sampler) -> ProcessKey {
        let snapshot = sampler.sample().expect("sample");
        let process = snapshot
            .processes
            .iter()
            .find(|process| process.key.pid == self.0.id())
            .expect("the child is listed");
        assert_eq!(process.name, "sleep");
        assert_eq!(process.parent, std::process::id());
        process.key
    }

    fn running(&mut self) -> bool {
        self.0.try_wait().expect("try_wait").is_none()
    }

    /// Waits for the exit and returns the signal that caused it.
    fn signal(&mut self) -> Option<i32> {
        self.0.wait().expect("wait").signal()
    }
}

impl Drop for Sleeper {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn quit_sends_sigterm_to_the_child() {
    let mut sampler = platform_sampler();
    let mut child = Sleeper::new();
    let key = child.key(sampler.as_mut());

    end_process(
        sampler.as_mut(),
        i64::from(key.pid),
        key.start,
        Termination::Quit,
    )
    .expect("the child may be signalled");

    assert_eq!(child.signal(), Some(15));
}

#[test]
fn force_quit_sends_sigkill_to_the_child() {
    let mut sampler = platform_sampler();
    let mut child = Sleeper::new();
    let key = child.key(sampler.as_mut());

    end_process(
        sampler.as_mut(),
        i64::from(key.pid),
        key.start,
        Termination::Force,
    )
    .expect("the child may be signalled");

    assert_eq!(child.signal(), Some(9));
}

#[test]
fn a_wrong_start_time_leaves_the_child_alone() {
    let mut sampler = platform_sampler();
    let mut child = Sleeper::new();
    let key = child.key(sampler.as_mut());

    let result = end_process(
        sampler.as_mut(),
        i64::from(key.pid),
        key.start.wrapping_sub(1),
        Termination::Force,
    );

    assert_eq!(result, Err(SignalError::Replaced(key.pid)));
    assert!(child.running());
}

#[test]
fn an_exited_child_is_reported_as_gone() {
    let mut sampler = platform_sampler();
    let mut child = Sleeper::new();
    let key = child.key(sampler.as_mut());
    child.0.kill().expect("kill the own child");
    child.0.wait().expect("collect the own child");

    let result = end_process(
        sampler.as_mut(),
        i64::from(key.pid),
        key.start,
        Termination::Quit,
    );

    assert_eq!(result, Err(SignalError::Gone(key.pid)));
}

#[test]
fn the_sampler_reads_this_machine() {
    let mut sampler = platform_sampler();
    let snapshot = sampler.sample().expect("sample");
    assert!(snapshot.cores > 0);
    assert!(snapshot.memory.total > 0);
    assert!(snapshot.memory.used > 0 && snapshot.memory.used <= snapshot.memory.total);
    let own = snapshot
        .processes
        .iter()
        .find(|process| process.key.pid == std::process::id())
        .expect("this test is listed");
    assert!(own.memory > 0);
    assert_eq!(sampler.start_of(own.key.pid), Ok(Some(own.key.start)));
    let line = sampler
        .command_line(own.key.pid)
        .expect("command line")
        .expect("this test has a command line");
    assert!(line.contains("signals"), "{line}");
}
