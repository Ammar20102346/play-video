//! End-to-end interactive workflow orchestration.
//!
//! Selection/process logic lives in dedicated modules; this file wires them
//! together and owns cleanup order:
//! 1. Preflight session, tools and Hyprland IPC.
//! 2. Prompt for capture mode and validate the mouse-selected target.
//! 3. Ask both audio questions and prepare (or fail to prepare) audio safely.
//! 4. Start wf-recorder, wait for Ctrl+C/SIGTERM, finalize, validate, clean up
//!    audio, then publish the MP4 atomically under its final timestamped name.

use std::fs;
use std::path::{Path, PathBuf};

use crate::audio::{self, AudioOptions, AudioPlan};
use crate::deps;
use crate::error::AppError;
use crate::hyprland;
use crate::input::{self, PromptIo};
use crate::output::{self, TempRecording};
use crate::recorder::Recorder;
use crate::selection::{self, CaptureTarget};
use crate::signals;

/// Run the complete interactive recording workflow.
///
/// On success returns the absolute path of the published MP4. The caller is
/// responsible for printing the final concise confirmation.
pub fn run_interactive(io: &mut dyn PromptIo) -> Result<PathBuf, AppError> {
    signals::check()?;

    // Preflight: native Hyprland/Wayland session, required commands, and live
    // Hyprland IPC must all work before any user-facing selection or file work.
    hyprland::check_session_environment()?;
    deps::check_required_tools()?;
    let monitors = hyprland::fetch_monitors()?;

    let mode = input::prompt_capture_mode(io)?;
    signals::check()?;

    let target = selection::select_target(io, mode, &monitors)?;
    signals::check()?;

    // Both audio questions are always asked, in this order, with defaults
    // Yes (system) and No (microphone).
    let (system_audio, microphone_audio) = input::prompt_audio_options(io)?;
    signals::check()?;

    let mut audio_plan = audio::prepare(AudioOptions {
        system: system_audio,
        microphone: microphone_audio,
    })?;
    signals::check()?;

    for warning in audio_plan.warnings() {
        io.write_line(&format!("Warning: {warning}"))?;
    }
    signals::check()?;

    record_and_save(io, &target, &mut audio_plan)
}

fn validate_recording_artifact(path: &Path) -> Result<(), AppError> {
    let metadata = fs::metadata(path).map_err(|error| {
        AppError::failed(format!(
            "wf-recorder finished but the recording file could not be inspected: {error}"
        ))
    })?;
    if !metadata.is_file() {
        return Err(AppError::failed(
            "wf-recorder finished but the recording is not a regular file. No recording was saved.",
        ));
    }
    if metadata.len() == 0 {
        return Err(AppError::failed(
            "wf-recorder finished but produced an empty file. No recording was saved.",
        ));
    }
    Ok(())
}

/// Start the recorder, wait for a stop signal, verify the result, remove
/// temporary audio routing, and publish the finished file.
fn record_and_save(
    io: &mut dyn PromptIo,
    target: &CaptureTarget,
    audio_plan: &mut AudioPlan,
) -> Result<PathBuf, AppError> {
    let timestamp = output::current_local_timestamp()?;
    let directory = output::recording_directory()?;
    output::ensure_output_directory(&directory)?;

    // The temporary path is hidden and finalized before publication. Its
    // guard removes any partial file on every error path.
    let mut temporary = TempRecording::new(&directory)?;
    signals::check()?;

    let mut recorder = Recorder::spawn(target, audio_plan.capture_source(), temporary.path())?;
    recorder.wait_until_started()?;

    io.write_line("Recording... Press Ctrl+C to stop and save.")?;

    // Blocks until a termination signal arrives, then sends SIGINT to
    // wf-recorder and waits for the MP4 container to be finalized. Any
    // unexpected child exit is returned as an error.
    recorder.wait_for_stop()?;

    // From here on the recorder has exited and the output file is closed.
    validate_recording_artifact(temporary.path())?;

    // Unload temporary PipeWire modules before making the recording visible.
    // If cleanup fails, the temporary recording is discarded rather than
    // reporting success with leftover audio routing.
    audio_plan.cleanup()?;

    let published = output::publish_recording(temporary.path(), &directory, &timestamp)?;
    temporary.disarm();

    // Return an absolute path even if HOME was configured with a relative
    // or symlinked path. Publication already succeeded, so canonicalization
    // failure falls back to the constructed absolute-enough path.
    Ok(fs::canonicalize(&published).unwrap_or(published))
}
