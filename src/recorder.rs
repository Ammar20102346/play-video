//! wf-recorder process construction, monitoring and graceful shutdown.

use std::ffi::OsString;
use std::fs;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use crate::error::AppError;
use crate::output::TempLog;
use crate::process_util::{self, POLL_INTERVAL};
use crate::selection::CaptureTarget;
use crate::signals;

/// Constant output frame rate. Duplicated frames keep A/V timing predictable.
pub const FRAME_RATE: u32 = 30;
/// libx264 speed/compression trade-off suitable for realtime software encoding.
pub const X264_PRESET: &str = "veryfast";
/// Constant Rate Factor; lower is higher quality. 20 is visually high quality.
pub const X264_CRF: u32 = 20;
/// AAC codec used whenever either audio source is enabled.
pub const AUDIO_CODEC: &str = "aac";
/// Audio sample rate for AAC capture.
pub const AUDIO_SAMPLE_RATE: u32 = 48_000;

const STARTUP_PROBE: Duration = Duration::from_millis(350);
const GRACEFUL_STOP_TIMEOUT: Duration = Duration::from_secs(15);
const SIGTERM_GRACE: Duration = Duration::from_secs(3);
const LOG_TAIL_LINES: usize = 14;
const LOG_TAIL_MAX_CHARS: usize = 3_000;

/// Build the wf-recorder argument vector.
///
/// All arguments are passed directly through `Command::arg`/`args`; no shell
/// is involved. Audio options are only present when a capture source is given.
pub fn build_wf_recorder_args(
    temporary_output: &Path,
    target: &CaptureTarget,
    audio_source: Option<&str>,
) -> Vec<OsString> {
    let frame_rate = FRAME_RATE.to_string();
    let crf = format!("crf={X264_CRF}");
    let preset = format!("preset={X264_PRESET}");
    let sample_rate = AUDIO_SAMPLE_RATE.to_string();

    let mut args: Vec<OsString> = Vec::new();
    let push = |args: &mut Vec<OsString>, value: &str| args.push(OsString::from(value));

    push(&mut args, "-y");
    push(&mut args, "-f");
    args.push(temporary_output.as_os_str().to_os_string());
    push(&mut args, "-m");
    push(&mut args, "mp4");
    push(&mut args, "-c");
    push(&mut args, "libx264");
    push(&mut args, "-r");
    push(&mut args, &frame_rate);
    push(&mut args, "-p");
    push(&mut args, &preset);
    push(&mut args, "-p");
    push(&mut args, &crf);

    match target {
        CaptureTarget::Region(geometry) | CaptureTarget::Window { geometry, .. } => {
            push(&mut args, "-g");
            push(&mut args, &geometry.to_wf_arg());
        }
        CaptureTarget::Monitor(monitor) => {
            push(&mut args, "-o");
            args.push(OsString::from(&monitor.name));
        }
    }

    if let Some(source) = audio_source {
        push(&mut args, "-C");
        push(&mut args, AUDIO_CODEC);
        push(&mut args, "-R");
        push(&mut args, &sample_rate);
        // wf-recorder's optional audio argument must be attached with '='.
        args.push(OsString::from(format!("--audio={source}")));
    }

    args
}

fn exit_status_label(status: &ExitStatus) -> String {
    if let Some(code) = status.code() {
        format!("exit code {code}")
    } else if let Some(signal) = status.signal() {
        format!("signal {signal}")
    } else {
        "unknown status".to_string()
    }
}

fn tail_of_log(contents: &str) -> String {
    let lines: Vec<&str> = contents
        .lines()
        .map(str::trim_end)
        .filter(|line| !line.trim().is_empty())
        .collect();
    let start = lines.len().saturating_sub(LOG_TAIL_LINES);
    let mut tail = lines[start..].join("\n");
    let char_count = tail.chars().count();
    if char_count > LOG_TAIL_MAX_CHARS {
        let skip = char_count - LOG_TAIL_MAX_CHARS;
        let shortened: String = tail.chars().skip(skip).collect();
        tail = format!("…{shortened}");
    }
    tail
}

/// A running wf-recorder child in its own process group.
///
/// Dropping a recorder that has not been reaped terminates its process group
/// and reaps the child, so error paths never leave an orphan behind.
pub struct Recorder {
    child: Child,
    pid: u32,
    log: TempLog,
    exited: bool,
}

impl Recorder {
    /// Spawn wf-recorder writing to `temporary_output`.
    pub fn spawn(
        target: &CaptureTarget,
        audio_source: Option<&str>,
        temporary_output: &Path,
    ) -> Result<Self, AppError> {
        let (log, log_file) = TempLog::create()?;
        let args = build_wf_recorder_args(temporary_output, target, audio_source);

        let child = Command::new("wf-recorder")
            .args(&args)
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::from(log_file))
            .process_group(0)
            .spawn()
            .map_err(|error| {
                AppError::failed(format!(
                    "Could not start wf-recorder: {error}.\n\
                     Install it on Arch Linux with: sudo pacman -S wf-recorder"
                ))
            })?;

        let pid = child.id();
        Ok(Self {
            child,
            pid,
            log,
            exited: false,
        })
    }

    fn log_contents(&self) -> String {
        fs::read_to_string(self.log.path())
            .map(|contents| tail_of_log(&contents))
            .unwrap_or_default()
    }

    fn error_with_log(&self, headline: String) -> AppError {
        let log = self.log_contents();
        if log.is_empty() {
            AppError::failed(headline)
        } else {
            AppError::failed(format!(
                "{headline}\nRecorder diagnostics (last lines):\n{log}"
            ))
        }
    }

    /// Give wf-recorder a short startup window and detect immediate failures
    /// (bad geometry, missing encoder, unreadable audio source, lost output).
    ///
    /// Returns `Interrupted` if a termination signal arrives during the probe;
    /// the caller drops the recorder, which stops it and discards the partial
    /// temporary file.
    pub fn wait_until_started(&mut self) -> Result<(), AppError> {
        let deadline = Instant::now() + STARTUP_PROBE;
        loop {
            if let Some(signal) = signals::received() {
                return Err(AppError::Interrupted(signal));
            }

            match self.child.try_wait() {
                Ok(Some(status)) => {
                    self.exited = true;
                    let headline = format!(
                        "wf-recorder failed to start ({}). No recording was saved.",
                        exit_status_label(&status)
                    );
                    return Err(self.error_with_log(headline));
                }
                Ok(None) => {}
                Err(error) => {
                    return Err(AppError::failed(format!(
                        "Could not monitor the wf-recorder process: {error}"
                    )));
                }
            }

            let now = Instant::now();
            if now >= deadline {
                return Ok(());
            }
            thread::sleep(POLL_INTERVAL.min(deadline.saturating_duration_since(now)));
        }
    }

    /// Wait for a termination signal (Ctrl+C / SIGTERM / SIGHUP), then stop
    /// wf-recorder gracefully and wait for MP4 finalization.
    ///
    /// An unexpected recorder exit before any signal is an error and never
    /// publishes a recording.
    pub fn wait_for_stop(&mut self) -> Result<(), AppError> {
        loop {
            if signals::received().is_some() {
                return self.stop_gracefully();
            }

            match self.child.try_wait() {
                Ok(Some(status)) => {
                    self.exited = true;
                    let headline = format!(
                        "wf-recorder stopped unexpectedly ({}). No recording was saved.",
                        exit_status_label(&status)
                    );
                    return Err(self.error_with_log(headline));
                }
                Ok(None) => thread::sleep(POLL_INTERVAL),
                Err(error) => {
                    return Err(AppError::failed(format!(
                        "Could not monitor the wf-recorder process: {error}"
                    )));
                }
            }
        }
    }

    /// Send SIGINT to the recorder's process group so its SIGINT handler can
    /// flush the encoder and finalize the MP4 trailer. If it does not exit in
    /// time, escalate to SIGTERM/SIGKILL and report failure (an unfinished MP4
    /// must never be published).
    fn stop_gracefully(&mut self) -> Result<(), AppError> {
        let _ = process_util::signal_process_group(self.pid, libc::SIGINT);

        match process_util::wait_for_exit(&mut self.child, GRACEFUL_STOP_TIMEOUT) {
            Ok(Some(status)) => {
                self.exited = true;
                if status.success() {
                    return Ok(());
                }
                let headline = format!(
                    "wf-recorder could not finalize the recording ({}). No recording was saved.",
                    exit_status_label(&status)
                );
                return Err(self.error_with_log(headline));
            }
            Ok(None) => {}
            Err(error) => {
                return Err(AppError::failed(format!(
                    "Could not wait for wf-recorder to stop: {error}"
                )));
            }
        }

        // The graceful stop timed out. Escalate but still reap the child.
        let _ = process_util::signal_process_group(self.pid, libc::SIGTERM);
        match process_util::wait_for_exit(&mut self.child, SIGTERM_GRACE) {
            Ok(Some(_)) => {}
            Ok(None) | Err(_) => {
                let _ = process_util::signal_process_group(self.pid, libc::SIGKILL);
                let _ = self.child.wait();
            }
        }
        self.exited = true;

        Err(self.error_with_log(format!(
            "wf-recorder did not stop within {} seconds and was terminated. \
             The unfinished recording was discarded.",
            GRACEFUL_STOP_TIMEOUT.as_secs()
        )))
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        if self.exited {
            return;
        }

        match self.child.try_wait() {
            Ok(Some(_)) => {
                self.exited = true;
                return;
            }
            Ok(None) => {}
            Err(_) => {}
        }

        // Error/cancellation cleanup: ask politely, then force the whole group
        // and reap. The partial temporary file is deleted by its own guard.
        let _ = process_util::signal_process_group(self.pid, libc::SIGTERM);
        if let Ok(Some(_)) = process_util::wait_for_exit(&mut self.child, Duration::from_secs(1)) {
            self.exited = true;
            return;
        }
        let _ = process_util::signal_process_group(self.pid, libc::SIGKILL);
        let _ = self.child.wait();
        self.exited = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Geometry;
    use crate::hyprland::{Monitor, WorkspaceRef};

    fn monitor() -> Monitor {
        Monitor {
            id: 0,
            name: "HDMI-A-1".to_string(),
            pixel_width: 2560,
            pixel_height: 1440,
            scale: 1.0,
            transform: 0,
            bounds: Geometry::new(0, 0, 2560, 1440).unwrap(),
            active_workspace: WorkspaceRef {
                id: Some(1),
                name: "1".to_string(),
            },
            special_workspace: WorkspaceRef::default(),
            focused: true,
        }
    }

    fn strings(args: &[OsString]) -> Vec<String> {
        args.iter()
            .map(|argument| argument.to_string_lossy().into_owned())
            .collect()
    }

    fn has_pair(args: &[String], first: &str, second: &str) -> bool {
        args.windows(2)
            .any(|pair| pair[0] == first && pair[1] == second)
    }

    #[test]
    fn builds_video_only_region_arguments_without_audio_options() {
        let temp = Path::new("/tmp/out/.partial.mp4");
        let target = CaptureTarget::Region(Geometry::new(10, 20, 640, 360).unwrap());
        let args = strings(&build_wf_recorder_args(temp, &target, None));

        assert_eq!(args[0], "-y");
        assert_eq!(args[1], "-f");
        assert_eq!(args[2], "/tmp/out/.partial.mp4");
        assert!(has_pair(&args, "-m", "mp4"));
        assert!(has_pair(&args, "-c", "libx264"));
        assert!(has_pair(&args, "-r", &FRAME_RATE.to_string()));
        assert!(has_pair(&args, "-p", "preset=veryfast"));
        assert!(has_pair(&args, "-p", "crf=20"));
        assert!(has_pair(&args, "-g", "10,20 640x360"));
        assert!(!args.iter().any(|arg| arg.contains("--audio")));
        assert!(!args.iter().any(|arg| arg == "-C"));
        assert!(!args.iter().any(|arg| arg == "-R"));
    }

    #[test]
    fn builds_window_geometry_and_audio_arguments() {
        let temp = Path::new("/tmp/out/.partial.mp4");
        let target = CaptureTarget::Window {
            geometry: Geometry::new(-100, 50, 800, 600).unwrap(),
            title: "Editor".to_string(),
        };
        let args = strings(&build_wf_recorder_args(
            temp,
            &target,
            Some("alsa_output.analog.monitor"),
        ));

        assert!(has_pair(&args, "-g", "-100,50 800x600"));
        assert!(has_pair(&args, "-C", "aac"));
        assert!(has_pair(&args, "-R", "48000"));
        assert!(args
            .iter()
            .any(|arg| arg == "--audio=alsa_output.analog.monitor"));
    }

    #[test]
    fn builds_full_screen_arguments_by_output_name() {
        let temp = Path::new("/tmp/out/.partial.mp4");
        let target = CaptureTarget::Monitor(monitor());
        let args = strings(&build_wf_recorder_args(temp, &target, None));
        assert!(has_pair(&args, "-o", "HDMI-A-1"));
        assert!(!args.iter().any(|arg| arg == "-g"));
    }

    #[test]
    fn mixes_both_audio_options_into_one_aac_track_argument() {
        let temp = Path::new("/tmp/out/.partial.mp4");
        let target = CaptureTarget::Monitor(monitor());
        let args = strings(&build_wf_recorder_args(
            temp,
            &target,
            Some("play_video_mix_1_2.monitor"),
        ));
        // wf-recorder receives one capture source (the temporary mix monitor);
        // the two real sources were combined by PipeWire before this point.
        let audio_flags: Vec<&String> = args
            .iter()
            .filter(|arg| arg.starts_with("--audio="))
            .collect();
        assert_eq!(audio_flags.len(), 1);
        assert_eq!(audio_flags[0], "--audio=play_video_mix_1_2.monitor");
        assert_eq!(
            args.windows(2)
                .filter(|pair| pair[0] == "-C" && pair[1] == "aac")
                .count(),
            1
        );
    }

    #[test]
    fn formats_tail_of_recorder_log() {
        assert_eq!(tail_of_log("one\n\ntwo\r\nthree"), "one\ntwo\nthree");
        let many: String = (0..40).map(|i| format!("line {i}\n")).collect();
        let tail = tail_of_log(&many);
        assert!(tail.starts_with("line 26"));
        assert!(tail.ends_with("line 39"));
        assert!(!tail.contains("line 25"));
    }
}
