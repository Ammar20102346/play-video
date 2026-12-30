//! Interactive screen selection through slurp, combined with Hyprland data.

use std::fs::File;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::thread;
use std::time::Duration;

use crate::error::AppError;
use crate::geometry::{validate_monitor_mode, validate_region_in_monitors, Geometry};
use crate::hyprland::{self, pick_window_at, window_capture_geometry, Monitor};
use crate::input::{CaptureMode, PromptIo};
use crate::process_util::{self, POLL_INTERVAL};
use crate::signals;

const SLURP_TERMINATE_GRACE: Duration = Duration::from_millis(400);

/// A validated capture target.
#[derive(Debug, Clone, PartialEq)]
pub enum CaptureTarget {
    /// A rectangle inside one monitor, with even dimensions.
    Region(Geometry),
    /// A complete monitor, captured by wf-recorder output name.
    Monitor(Monitor),
    /// The visible geometry of a clicked window, clipped and even-sized.
    Window { geometry: Geometry, title: String },
}

impl CaptureTarget {
    /// Geometry for region/window targets. Full monitors are addressed by
    /// output name and therefore have no explicit geometry argument.
    pub fn geometry(&self) -> Option<Geometry> {
        match self {
            Self::Region(geometry) | Self::Window { geometry, .. } => Some(*geometry),
            Self::Monitor(_) => None,
        }
    }
}

/// Outcome of one slurp invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
enum SlurpOutcome {
    Selected(String),
    Cancelled,
}

fn cancelled() -> AppError {
    AppError::Cancelled("Selection cancelled. No recording was created.".to_string())
}

fn spawn_slurp(args: &[&str]) -> Result<Child, AppError> {
    let mut command = Command::new("slurp");
    command
        .args(args)
        .env("LC_ALL", "C")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);

    // slurp switches from interactive pointer selection to reading predefined
    // rectangles from stdin whenever stdin is not a TTY. Connect it to the
    // controlling terminal so region selection still works if the parent's
    // stdin was redirected (for example, piped menu answers). If there is no
    // controlling terminal, keep the previous stdin behaviour.
    match File::open("/dev/tty") {
        Ok(tty) => {
            command.stdin(Stdio::from(tty));
        }
        Err(_) => {
            command.stdin(Stdio::inherit());
        }
    }

    command.spawn().map_err(|error| {
        AppError::failed(format!(
            "Could not start slurp: {error}.\n\
             Install it on Arch Linux with: sudo pacman -S slurp"
        ))
    })
}

fn status_description(status: &ExitStatus) -> String {
    if let Some(code) = status.code() {
        format!("exit code {code}")
    } else if let Some(signal) = status.signal() {
        format!("signal {signal}")
    } else {
        "unknown status".to_string()
    }
}

/// slurp reports a cancelled selection as exit status 1, no stdout, and the
/// diagnostic "selection cancelled" on stderr. Older/newer builds may omit the
/// message, so an empty stderr with no stdout is also treated as cancellation.
/// Connection/protocol failures have different stderr and remain errors.
fn is_slurp_cancellation(code: Option<i32>, stdout: &str, stderr: &str) -> bool {
    if code != Some(1) || !stdout.is_empty() {
        return false;
    }
    let message = stderr.to_ascii_lowercase();
    message.is_empty()
        || message.contains("selection cancelled")
        || message.contains("selection canceled")
}

fn parse_slurp_output(output: &Output) -> Result<SlurpOutcome, AppError> {
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();

    if output.status.success() {
        if stdout.is_empty() {
            return Err(AppError::failed(
                "slurp finished without returning a selection. Please try again.",
            ));
        }
        return Ok(SlurpOutcome::Selected(stdout));
    }

    if is_slurp_cancellation(output.status.code(), &stdout, &stderr) {
        return Ok(SlurpOutcome::Cancelled);
    }

    Err(AppError::failed(format!(
        "slurp could not complete the screen selection ({}).\n\
         {}\n\
         Make sure you are in a Hyprland Wayland session and that slurp is installed \
         (sudo pacman -S slurp).",
        status_description(&output.status),
        if stderr.is_empty() {
            "No error output was produced.".to_string()
        } else {
            format!("slurp said: {stderr}")
        }
    )))
}

/// Run slurp in its own process group, wait while checking for termination
/// signals, and classify its result. stdout/stderr are small and captured via
/// pipes; slurp only writes at exit, so polling before reading cannot fill the
/// pipes.
fn run_slurp(args: &[&str]) -> Result<SlurpOutcome, AppError> {
    signals::check()?;
    let mut child = spawn_slurp(args)?;

    loop {
        if let Some(signal) = signals::received() {
            let _ = process_util::terminate_process_group(&mut child, SLURP_TERMINATE_GRACE);
            let _ = child.wait_with_output();
            return Err(AppError::Interrupted(signal));
        }

        match child.try_wait() {
            Ok(Some(_status)) => break,
            Ok(None) => thread::sleep(POLL_INTERVAL),
            Err(error) => {
                let _ = process_util::terminate_process_group(&mut child, SLURP_TERMINATE_GRACE);
                let _ = child.wait_with_output();
                return Err(AppError::failed(format!(
                    "Could not monitor slurp while selecting on screen: {error}"
                )));
            }
        }
    }

    let output = child.wait_with_output().map_err(|error| {
        AppError::failed(format!(
            "Could not collect slurp's selection result: {error}"
        ))
    })?;
    parse_slurp_output(&output)
}

/// Parse slurp's point output (`"%x,%y"`).
fn parse_point(input: &str) -> Result<(i32, i32), String> {
    let trimmed = input.trim();
    let (x, y) = trimmed
        .split_once(',')
        .ok_or_else(|| format!("invalid point '{trimmed}'"))?;
    let x = x
        .trim()
        .parse::<i32>()
        .map_err(|_| format!("invalid x coordinate in point '{trimmed}'"))?;
    let y = y
        .trim()
        .parse::<i32>()
        .map_err(|_| format!("invalid y coordinate in point '{trimmed}'"))?;
    Ok((x, y))
}

fn monitor_bounds(monitors: &[Monitor]) -> Vec<Geometry> {
    monitors.iter().map(|monitor| monitor.bounds).collect()
}

/// Select a rectangular region inside one monitor.
pub fn select_region(
    io: &mut dyn PromptIo,
    monitors: &[Monitor],
) -> Result<CaptureTarget, AppError> {
    io.write_line("Drag to select a region. Press Esc to cancel.")?;

    let selection = match run_slurp(&["-d"])? {
        SlurpOutcome::Cancelled => return Err(cancelled()),
        SlurpOutcome::Selected(text) => text,
    };

    let geometry = Geometry::parse_slurp(&selection).map_err(|error| {
        AppError::failed(format!(
            "Could not understand slurp's region selection '{selection}': {error}"
        ))
    })?;
    let geometry = validate_region_in_monitors(geometry, &monitor_bounds(monitors))
        .map_err(|error| AppError::failed(format!("Invalid region selection: {error}")))?;
    Ok(CaptureTarget::Region(geometry))
}

/// Select a complete monitor. With one active monitor it is chosen
/// automatically; with several, slurp overlays clickable output rectangles and
/// the user clicks the desired one.
pub fn select_fullscreen(
    io: &mut dyn PromptIo,
    monitors: &[Monitor],
) -> Result<CaptureTarget, AppError> {
    if monitors.is_empty() {
        return Err(AppError::failed(
            "No active monitors were found in Hyprland.",
        ));
    }

    if monitors.len() == 1 {
        let monitor = &monitors[0];
        io.write_line(&format!(
            "Using the only monitor: {} ({}x{}).",
            monitor.name, monitor.pixel_width, monitor.pixel_height
        ))?;
        validate_monitor_mode(monitor.pixel_width, monitor.pixel_height).map_err(|error| {
            AppError::failed(format!("Cannot record monitor '{}': {error}", monitor.name))
        })?;
        return Ok(CaptureTarget::Monitor(monitor.clone()));
    }

    io.write_line("Click the monitor to record. Press Esc to cancel.")?;
    let name = match run_slurp(&["-o", "-r", "-f", "%o"])? {
        SlurpOutcome::Cancelled => return Err(cancelled()),
        SlurpOutcome::Selected(text) => text,
    };

    let monitor = monitors
        .iter()
        .find(|monitor| monitor.name == name)
        .ok_or_else(|| {
            let available = monitors
                .iter()
                .map(|monitor| monitor.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            AppError::failed(format!(
                "slurp selected unknown monitor '{name}'. Active monitors: {available}."
            ))
        })?;
    validate_monitor_mode(monitor.pixel_width, monitor.pixel_height).map_err(|error| {
        AppError::failed(format!("Cannot record monitor '{}': {error}", monitor.name))
    })?;
    Ok(CaptureTarget::Monitor(monitor.clone()))
}

fn concise_label(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let prefix: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{prefix}…")
    } else {
        prefix
    }
}

/// Let the user click a window. slurp returns the clicked global point; the
/// window under that point is resolved from a fresh Hyprland client/monitor
/// query and its geometry is clipped to the monitor and made even-sized.
///
/// A click on a gap or layer-shell surface (where no eligible window exists)
/// re-prompts instead of failing. Escape cancels.
pub fn select_window(
    io: &mut dyn PromptIo,
    _initial_monitors: &[Monitor],
) -> Result<CaptureTarget, AppError> {
    io.write_line("Click the window to record. Press Esc to cancel.")?;

    loop {
        let point_text = match run_slurp(&["-p", "-f", "%x,%y"])? {
            SlurpOutcome::Cancelled => return Err(cancelled()),
            SlurpOutcome::Selected(text) => text,
        };
        let (x, y) = parse_point(&point_text).map_err(|error| {
            AppError::failed(format!(
                "Could not understand slurp's click position '{point_text}': {error}"
            ))
        })?;

        let monitors = hyprland::fetch_monitors()?;
        let windows = hyprland::fetch_windows()?;
        let Some(window) = pick_window_at(&windows, &monitors, x, y) else {
            io.write_line(&format!(
                "No recordable window was found at ({x}, {y}). Click a visible window to try again, \
                 or press Esc to cancel."
            ))?;
            continue;
        };

        match window_capture_geometry(window, &monitors) {
            Ok(geometry) => {
                return Ok(CaptureTarget::Window {
                    geometry,
                    title: window.display_name(),
                });
            }
            Err(error) => {
                let label = concise_label(&window.display_name(), 60);
                io.write_line(&format!(
                    "The window '{label}' cannot be recorded: {error}. Click another window, or \
                     press Esc to cancel."
                ))?;
            }
        }
    }
}

/// Select a capture target for the chosen mode.
pub fn select_target(
    io: &mut dyn PromptIo,
    mode: CaptureMode,
    monitors: &[Monitor],
) -> Result<CaptureTarget, AppError> {
    match mode {
        CaptureMode::Region => select_region(io, monitors),
        CaptureMode::FullScreen => select_fullscreen(io, monitors),
        CaptureMode::Window => select_window(io, monitors),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_slurp_points_including_negative_values() {
        assert_eq!(parse_point("777,555\n").unwrap(), (777, 555));
        assert_eq!(parse_point("-120, -40").unwrap(), (-120, -40));
        assert!(parse_point("777").is_err());
        assert!(parse_point("777,abc").is_err());
        assert!(parse_point("1,2,3").is_err());
    }

    #[test]
    fn classifies_slurp_cancellation_correctly() {
        assert!(is_slurp_cancellation(Some(1), "", "selection cancelled"));
        assert!(is_slurp_cancellation(Some(1), "", "Selection canceled\n"));
        assert!(is_slurp_cancellation(Some(1), "", ""));
        assert!(!is_slurp_cancellation(
            Some(1),
            "",
            "Failed to connect to Wayland display"
        ));
        assert!(!is_slurp_cancellation(
            Some(1),
            "10,10 20x20",
            "selection cancelled"
        ));
        assert!(!is_slurp_cancellation(None, "", "selection cancelled"));
        assert!(!is_slurp_cancellation(Some(2), "", "selection cancelled"));
    }

    #[test]
    fn truncates_long_window_labels_for_messages() {
        assert_eq!(concise_label("short title", 60), "short title");
        let long = "x".repeat(80);
        let shortened = concise_label(&long, 60);
        assert_eq!(shortened.chars().count(), 61);
        assert!(shortened.ends_with('…'));
    }
}
