//! Helpers for child processes that run in their own process group.

use std::io;
use std::process::{Child, ExitStatus};
use std::thread;
use std::time::{Duration, Instant};

/// Poll interval used while waiting for a child that must remain responsive
/// to our signal flag or stop timeout.
pub const POLL_INTERVAL: Duration = Duration::from_millis(25);

/// Send a signal to the process group whose leader is `pid`.
///
/// Every helper and recorder process is spawned with `process_group(0)`, so
/// its process group ID equals its PID. `ESRCH` is treated as success: the
/// group is already gone, which is all cleanup needs.
pub fn signal_process_group(pid: u32, signal: i32) -> io::Result<()> {
    let pid = libc::pid_t::try_from(pid).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("process ID {pid} does not fit in pid_t"),
        )
    })?;

    // SAFETY: `kill(2)` has no memory-safety preconditions. A negative PID
    // addresses the process group with that ID; we never pass 0 or -1.
    let result = unsafe { libc::kill(-pid, signal) };
    if result == 0 {
        return Ok(());
    }

    let error = io::Error::last_os_error();
    if error.raw_os_error() == Some(libc::ESRCH) {
        Ok(())
    } else {
        Err(error)
    }
}

/// Wait up to `timeout` for `child` to exit, polling so the caller can remain
/// responsive. Returns `Ok(None)` if the timeout expires first.
pub fn wait_for_exit(child: &mut Child, timeout: Duration) -> io::Result<Option<ExitStatus>> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(Some(status));
        }

        let now = Instant::now();
        if now >= deadline {
            return Ok(None);
        }
        thread::sleep(POLL_INTERVAL.min(deadline.saturating_duration_since(now)));
    }
}

/// Terminate a child's process group: SIGTERM first, then SIGKILL after
/// `grace`. The direct child is always reaped before returning.
pub fn terminate_process_group(child: &mut Child, grace: Duration) -> io::Result<ExitStatus> {
    let pid = child.id();
    let _ = signal_process_group(pid, libc::SIGTERM);
    if let Some(status) = wait_for_exit(child, grace)? {
        return Ok(status);
    }

    let _ = signal_process_group(pid, libc::SIGKILL);
    child.wait()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};

    #[test]
    fn wait_for_exit_returns_status_for_finished_child() {
        let mut child = Command::new("/bin/sh")
            .args(["-c", "exit 0"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn /bin/sh");
        let status = wait_for_exit(&mut child, Duration::from_secs(5))
            .expect("wait should work")
            .expect("child should exit");
        assert!(status.success());
    }

    #[test]
    fn wait_for_exit_times_out_for_sleeping_child() {
        let mut child = Command::new("/bin/sh")
            .args(["-c", "sleep 10"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
            .expect("spawn /bin/sh");

        let early =
            wait_for_exit(&mut child, Duration::from_millis(60)).expect("wait should not fail");
        assert!(early.is_none());

        let _ = terminate_process_group(&mut child, Duration::from_millis(300));
    }
}
