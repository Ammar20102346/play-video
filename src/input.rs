//! Interactive terminal prompts, kept separate from process management so the
//! workflow can be exercised with a scripted [`PromptIo`] in tests.

use std::io::{self, Write};

use crate::error::AppError;
use crate::signals;

/// Capture mode chosen in the first menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureMode {
    Region,
    FullScreen,
    Window,
}

/// Abstraction over the terminal used by the interactive workflow.
pub trait PromptIo {
    /// Print one complete line.
    fn write_line(&mut self, line: &str) -> Result<(), AppError>;

    /// Print a prompt (without a newline), flush, and read one line.
    ///
    /// `Ok(None)` means end-of-file before any input was read.
    fn prompt_line(&mut self, prompt: &str) -> Result<Option<String>, AppError>;
}

/// Real terminal input/output backed by stdin and stdout.
///
/// Input is read with `poll(2)` plus raw `read(2)` rather than Rust's
/// `Stdin::read_line`. Standard `read_line` transparently retries `EINTR`,
/// which would make Ctrl+C at a prompt hang until the user presses Enter.
/// Polling lets the signal flag interrupt a prompt promptly. Bytes after the
/// first newline stay buffered for the next prompt (useful for piped input).
#[derive(Debug, Default)]
pub struct TerminalIo {
    pending: Vec<u8>,
}

impl TerminalIo {
    pub fn new() -> Self {
        Self::default()
    }

    fn read_line_interruptible(&mut self) -> Result<Option<String>, AppError> {
        loop {
            signals::check()?;

            if let Some(newline) = self.pending.iter().position(|byte| *byte == b'\n') {
                let line: Vec<u8> = self.pending.drain(..=newline).collect();
                return Ok(Some(String::from_utf8_lossy(&line).into_owned()));
            }

            let mut descriptor = libc::pollfd {
                fd: libc::STDIN_FILENO,
                events: libc::POLLIN,
                revents: 0,
            };
            // SAFETY: `descriptor` points to one valid `pollfd`; `poll(2)` only
            // reads/writes that struct during the call. A 100 ms timeout bounds
            // signal-flag latency even if a signal arrives between poll calls.
            let ready = unsafe { libc::poll(&mut descriptor, 1, 100) };
            if ready < 0 {
                let error = io::Error::last_os_error();
                if error.kind() == io::ErrorKind::Interrupted {
                    signals::check()?;
                    continue;
                }
                return Err(io_failure("Could not wait for terminal input", error));
            }
            if ready == 0 {
                continue;
            }

            let mut buffer = [0_u8; 1024];
            // SAFETY: `buffer` is valid writable memory of `buffer.len()`
            // bytes; STDIN_FILENO is a valid descriptor for this process and
            // `read(2)` does not retain the pointer.
            let count = unsafe {
                libc::read(
                    libc::STDIN_FILENO,
                    buffer.as_mut_ptr().cast::<libc::c_void>(),
                    buffer.len(),
                )
            };
            if count > 0 {
                self.pending.extend_from_slice(&buffer[..count as usize]);
                continue;
            }
            if count == 0 {
                // End-of-file. Return a final unterminated line if one exists;
                // otherwise report EOF to the caller.
                if self.pending.is_empty() {
                    return Ok(None);
                }
                let line = std::mem::take(&mut self.pending);
                return Ok(Some(String::from_utf8_lossy(&line).into_owned()));
            }

            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                signals::check()?;
                continue;
            }
            if error.kind() == io::ErrorKind::WouldBlock {
                continue;
            }
            return Err(io_failure("Could not read from the terminal", error));
        }
    }
}

fn io_failure(context: &str, error: io::Error) -> AppError {
    if let Some(signal) = signals::received() {
        AppError::Interrupted(signal)
    } else {
        AppError::failed(format!("{context}: {error}"))
    }
}

impl PromptIo for TerminalIo {
    fn write_line(&mut self, line: &str) -> Result<(), AppError> {
        let stdout = io::stdout();
        let mut handle = stdout.lock();
        writeln!(handle, "{line}")
            .and_then(|()| handle.flush())
            .map_err(|error| io_failure("Could not write to the terminal", error))
    }

    fn prompt_line(&mut self, prompt: &str) -> Result<Option<String>, AppError> {
        {
            let stdout = io::stdout();
            let mut handle = stdout.lock();
            handle
                .write_all(prompt.as_bytes())
                .and_then(|()| handle.flush())
                .map_err(|error| io_failure("Could not write the prompt to the terminal", error))?;
        }

        self.read_line_interruptible()
    }
}

/// Display the numbered capture-mode menu and prompt until a valid choice is
/// entered.
///
/// The three menu lines are intentionally exactly:
///
/// ```text
/// Select capture mode:
///   1) Region
///   2) Full screen
///   3) Window
/// ```
pub fn prompt_capture_mode(io: &mut dyn PromptIo) -> Result<CaptureMode, AppError> {
    io.write_line("Select capture mode:")?;
    io.write_line("  1) Region")?;
    io.write_line("  2) Full screen")?;
    io.write_line("  3) Window")?;

    loop {
        signals::check()?;
        let Some(line) = io.prompt_line("Choice [1-3]: ")? else {
            return Err(AppError::failed(
                "Input ended before a capture mode was selected.",
            ));
        };

        match line.trim() {
            "1" => return Ok(CaptureMode::Region),
            "2" => return Ok(CaptureMode::FullScreen),
            "3" => return Ok(CaptureMode::Window),
            "" => io.write_line("Please enter 1, 2, or 3.")?,
            other => {
                let shown: String = other.chars().take(40).collect();
                io.write_line(&format!("Invalid choice '{shown}'. Enter 1, 2, or 3."))?;
            }
        }
    }
}

/// Marker error returned when a yes/no answer is not recognised.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidAnswer;

/// Parse a yes/no answer.
///
/// An empty or whitespace-only line returns `default`. Common case-insensitive
/// forms `y`, `yes`, `n`, and `no` are accepted. Everything else is invalid.
pub fn parse_yes_no(input: &str, default: bool) -> Result<bool, InvalidAnswer> {
    let answer = input.trim();
    if answer.is_empty() {
        return Ok(default);
    }
    match answer.to_ascii_lowercase().as_str() {
        "y" | "yes" => Ok(true),
        "n" | "no" => Ok(false),
        _ => Err(InvalidAnswer),
    }
}

/// Ask a yes/no question, showing `[Y/n]` for a yes default or `[y/N]` for a
/// no default. Invalid answers print a clear message and re-prompt.
pub fn prompt_yes_no(
    io: &mut dyn PromptIo,
    question: &str,
    default: bool,
) -> Result<bool, AppError> {
    let indicator = if default { "[Y/n]" } else { "[y/N]" };
    let prompt = format!("{question} {indicator} ");

    loop {
        signals::check()?;
        let Some(line) = io.prompt_line(&prompt)? else {
            return Err(AppError::failed(format!(
                "Input ended before answering '{question}'."
            )));
        };

        match parse_yes_no(&line, default) {
            Ok(value) => return Ok(value),
            Err(InvalidAnswer) => {
                let shown = line.trim();
                let shown: String = shown.chars().take(40).collect();
                io.write_line(&format!(
                    "Invalid answer '{shown}'. Please enter y or n (or press Enter for the default)."
                ))?;
            }
        }
    }
}

/// Ask both independent audio questions in the required order and with the
/// required defaults: system audio Yes, microphone audio No.
pub fn prompt_audio_options(io: &mut dyn PromptIo) -> Result<(bool, bool), AppError> {
    let system_audio = prompt_yes_no(io, "Record system audio?", true)?;
    let microphone_audio = prompt_yes_no(io, "Record microphone audio?", false)?;
    Ok((system_audio, microphone_audio))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    #[derive(Debug, Default)]
    struct ScriptedIo {
        inputs: VecDeque<Option<String>>,
        prompts: Vec<String>,
        output: Vec<String>,
    }

    impl ScriptedIo {
        fn new(inputs: &[&str]) -> Self {
            Self {
                inputs: inputs
                    .iter()
                    .map(|line| Some((*line).to_string()))
                    .collect(),
                prompts: Vec::new(),
                output: Vec::new(),
            }
        }

        fn with_eof_after(inputs: &[&str]) -> Self {
            let mut io = Self::new(inputs);
            io.inputs.push_back(None);
            io
        }
    }

    impl PromptIo for ScriptedIo {
        fn write_line(&mut self, line: &str) -> Result<(), AppError> {
            self.output.push(line.to_string());
            Ok(())
        }

        fn prompt_line(&mut self, prompt: &str) -> Result<Option<String>, AppError> {
            self.prompts.push(prompt.to_string());
            Ok(self.inputs.pop_front().flatten())
        }
    }

    #[test]
    fn parses_all_common_yes_no_forms_case_insensitively() {
        for yes in ["y", "Y", "yes", "YES", "Yes", "  yEs  ", "y\n"] {
            assert_eq!(parse_yes_no(yes, false), Ok(true), "{yes:?}");
        }
        for no in ["n", "N", "no", "NO", "No", "  nO  ", "no\n"] {
            assert_eq!(parse_yes_no(no, true), Ok(false), "{no:?}");
        }
        for invalid in ["maybe", "0", "1", "yeah", "nope", "true", "false", "y n"] {
            assert_eq!(
                parse_yes_no(invalid, true),
                Err(InvalidAnswer),
                "{invalid:?}"
            );
        }
    }

    #[test]
    fn empty_answer_uses_the_requested_default() {
        assert_eq!(parse_yes_no("", true), Ok(true));
        assert_eq!(parse_yes_no("   \n", false), Ok(false));
        assert_eq!(parse_yes_no("\t", true), Ok(true));
    }

    #[test]
    fn displays_exact_capture_mode_menu_and_accepts_choices() {
        for (input, expected) in [
            ("1", CaptureMode::Region),
            (" 2 \n", CaptureMode::FullScreen),
            ("3", CaptureMode::Window),
        ] {
            let mut io = ScriptedIo::new(&[input]);
            assert_eq!(prompt_capture_mode(&mut io).unwrap(), expected);
            assert_eq!(
                io.output,
                vec![
                    "Select capture mode:",
                    "  1) Region",
                    "  2) Full screen",
                    "  3) Window",
                ]
            );
            assert_eq!(io.prompts, vec!["Choice [1-3]: "]);
        }
    }

    #[test]
    fn reprompts_for_invalid_menu_choices_then_accepts_valid_one() {
        let mut io = ScriptedIo::new(&["0", "region", "", " 3 "]);
        let mode = prompt_capture_mode(&mut io).unwrap();
        assert_eq!(mode, CaptureMode::Window);
        assert_eq!(
            io.output[4..],
            [
                "Invalid choice '0'. Enter 1, 2, or 3.",
                "Invalid choice 'region'. Enter 1, 2, or 3.",
                "Please enter 1, 2, or 3.",
            ]
        );
        assert_eq!(io.prompts.len(), 4);
    }

    #[test]
    fn menu_reports_closed_input() {
        let mut io = ScriptedIo::with_eof_after(&[]);
        let err = prompt_capture_mode(&mut io).unwrap_err();
        assert!(err
            .to_string()
            .contains("Input ended before a capture mode"));
    }

    #[test]
    fn audio_questions_use_required_prompts_and_defaults() {
        let mut io = ScriptedIo::new(&["", ""]);
        let (system, microphone) = prompt_audio_options(&mut io).unwrap();
        assert!(system, "system audio must default to Yes");
        assert!(!microphone, "microphone audio must default to No");
        assert_eq!(
            io.prompts,
            vec![
                "Record system audio? [Y/n] ",
                "Record microphone audio? [y/N] ",
            ]
        );
        assert!(io.output.is_empty());
    }

    #[test]
    fn audio_questions_accept_explicit_answers_in_all_combinations() {
        for (system_answer, microphone_answer, expected_system, expected_microphone) in [
            ("n", "n", false, false),
            ("YES", "no", true, false),
            ("No", "Yes", false, true),
            ("y", "y", true, true),
        ] {
            let mut io = ScriptedIo::new(&[system_answer, microphone_answer]);
            let (system, microphone) = prompt_audio_options(&mut io).unwrap();
            assert_eq!(system, expected_system);
            assert_eq!(microphone, expected_microphone);
        }
    }

    #[test]
    fn invalid_audio_answers_reprompt_clearly_until_valid() {
        let mut io = ScriptedIo::new(&["maybe", "", "what", "perhaps", "NO"]);
        let (system, microphone) = prompt_audio_options(&mut io).unwrap();
        assert!(system);
        assert!(!microphone);
        assert_eq!(
            io.prompts,
            vec![
                "Record system audio? [Y/n] ",
                "Record system audio? [Y/n] ",
                "Record microphone audio? [y/N] ",
                "Record microphone audio? [y/N] ",
                "Record microphone audio? [y/N] ",
            ]
        );
        assert_eq!(
            io.output,
            vec![
                "Invalid answer 'maybe'. Please enter y or n (or press Enter for the default).",
                "Invalid answer 'what'. Please enter y or n (or press Enter for the default).",
                "Invalid answer 'perhaps'. Please enter y or n (or press Enter for the default).",
            ]
        );
    }

    #[test]
    fn audio_question_reports_closed_input() {
        let mut io = ScriptedIo::with_eof_after(&["y"]);
        let err = prompt_audio_options(&mut io).unwrap_err();
        assert!(err.to_string().contains("Input ended before answering"));
        assert_eq!(io.prompts.len(), 2);
    }
}
