//! Error types shared by the interactive workflow and its helpers.

use std::fmt;

/// Top-level application error.
///
/// The three variants deliberately map to different exit behaviours:
/// - [`AppError::Cancelled`] is a normal user cancellation (for example Escape
///   in slurp) and exits successfully.
/// - [`AppError::Interrupted`] means SIGINT/SIGTERM/SIGHUP arrived before a
///   recording was started.
/// - [`AppError::Failed`] is a real failure and is printed as an error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppError {
    /// The user cancelled an interactive selection.
    Cancelled(String),
    /// A termination signal arrived before recording started.
    Interrupted(i32),
    /// A human-readable failure with an actionable explanation.
    Failed(String),
}

impl AppError {
    /// Convenience constructor for [`AppError::Failed`].
    pub fn failed(message: impl Into<String>) -> Self {
        Self::Failed(message.into())
    }
}

impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cancelled(message) | Self::Failed(message) => f.write_str(message),
            Self::Interrupted(signal) => write!(f, "interrupted by signal {signal}"),
        }
    }
}

impl std::error::Error for AppError {}
