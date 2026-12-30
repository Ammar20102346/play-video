//! Minimal, async-signal-safe termination signal handling.
//!
//! SIGINT, SIGTERM and SIGHUP are caught by a handler that only records the
//! signal number in an atomic. All cleanup (stopping child process groups,
//! removing temporary routes and files) happens in ordinary Rust code after
//! the atomic is observed. Child processes live in their own process groups,
//! so terminal Ctrl+C is delivered to `play-video` only and forwarded
//! deliberately when it is safe to finalize the MP4.

use std::io;
use std::sync::atomic::{AtomicI32, Ordering};

use crate::error::AppError;

static RECEIVED: AtomicI32 = AtomicI32::new(0);

extern "C" fn handle_signal(signal: libc::c_int) {
    // Preserve the first signal so diagnostics keep the original cause.
    let _ = RECEIVED.compare_exchange(0, signal, Ordering::SeqCst, Ordering::SeqCst);
}

/// Install handlers for SIGINT, SIGTERM and SIGHUP.
///
/// `SA_RESTART` is intentionally not set. That lets a blocking terminal read
/// return `EINTR` so Ctrl+C can interrupt a prompt instead of being ignored
/// until the user presses Enter.
pub fn install() -> Result<(), AppError> {
    // SAFETY: `action` is zero-initialised, then every field used by
    // `sigaction(2)` is filled in. The handler is a plain `extern "C"`
    // function that performs only a lock-free atomic operation, which is
    // async-signal-safe. `set` is a valid empty signal set.
    unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = handle_signal as *const () as usize;
        action.sa_flags = 0;
        libc::sigemptyset(&mut action.sa_mask);

        for signal in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
            if libc::sigaction(signal, &action, std::ptr::null_mut()) != 0 {
                return Err(AppError::failed(format!(
                    "Could not install the handler for signal {signal}: {}",
                    io::Error::last_os_error()
                )));
            }
        }
    }
    Ok(())
}

/// Return the first termination signal received, if any.
pub fn received() -> Option<i32> {
    let signal = RECEIVED.load(Ordering::SeqCst);
    (signal != 0).then_some(signal)
}

/// Turn a pending signal into [`AppError::Interrupted`].
pub fn check() -> Result<(), AppError> {
    match received() {
        Some(signal) => Err(AppError::Interrupted(signal)),
        None => Ok(()),
    }
}
