//! PipeWire/PulseAudio audio preparation through `pactl`.
//!
//! Audio is captured from the *current* default devices:
//! - system audio: `<default-sink>.monitor`
//! - microphone audio: `<default-source>`
//!
//! Single-source recordings capture that source directly. When both are
//! requested, a temporary null sink plus two `module-loopback` instances mix
//! them in the PipeWire graph, and wf-recorder captures the temporary sink's
//! monitor. Modules are identified by the IDs returned from `pactl
//! load-module` and unloaded in reverse order by an RAII guard and by an
//! explicit cleanup step. No persistent PipeWire configuration or default
//! device selection is modified.

use std::process::{Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::error::AppError;

pub const AUDIO_SAMPLE_RATE: u32 = 48_000;
pub const MIX_LATENCY_MS: u32 = 20;
const MIX_WAIT_TIMEOUT: Duration = Duration::from_secs(3);
const MIX_POLL_INTERVAL: Duration = Duration::from_millis(40);

/// The two independent audio choices.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AudioOptions {
    /// Capture the monitor of the current default output device.
    pub system: bool,
    /// Capture the current default input device.
    pub microphone: bool,
}

impl AudioOptions {
    pub fn any_enabled(self) -> bool {
        self.system || self.microphone
    }
}

/// Result of preparing audio before video capture begins.
///
/// Dropping the plan removes any temporary PipeWire modules.
#[derive(Debug)]
pub struct AudioPlan {
    capture_source: Option<String>,
    route: Option<AudioRoute>,
    warnings: Vec<String>,
}

impl AudioPlan {
    fn none() -> Self {
        Self {
            capture_source: None,
            route: None,
            warnings: Vec::new(),
        }
    }

    /// Source name to pass to `wf-recorder --audio=<source>`, if audio is on.
    pub fn capture_source(&self) -> Option<&str> {
        self.capture_source.as_deref()
    }

    /// Non-fatal notices for the user (for example, a muted microphone).
    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    /// Unload temporary modules. Safe to call more than once; failures leave
    /// the remaining modules registered so `Drop` can retry.
    pub fn cleanup(&mut self) -> Result<(), AppError> {
        match &mut self.route {
            Some(route) => route.cleanup(),
            None => Ok(()),
        }
    }
}

#[derive(Debug, Default)]
struct AudioRoute {
    /// Module IDs in load order.
    modules: Vec<u32>,
}

impl AudioRoute {
    fn cleanup(&mut self) -> Result<(), AppError> {
        if self.modules.is_empty() {
            return Ok(());
        }

        let pending = std::mem::take(&mut self.modules);
        let mut still_loaded = Vec::new();
        let mut errors = Vec::new();

        // Loopbacks were loaded after the null sink, so unload in reverse.
        for id in pending.into_iter().rev() {
            if let Err(error) = unload_module(id) {
                // An unload can fail because the module is already gone. Check
                // before treating it as a real cleanup failure.
                match loaded_module_ids() {
                    Ok(ids) if !ids.contains(&id) => {}
                    _ => {
                        errors.push(format!("#{id}: {error}"));
                        still_loaded.push(id);
                    }
                }
            }
        }

        // Restore load order for a possible retry from Drop.
        still_loaded.reverse();
        self.modules = still_loaded;

        if errors.is_empty() {
            Ok(())
        } else {
            Err(AppError::failed(format!(
                "Temporary PipeWire audio routing could not be removed ({}).\n\
                 Inspect temporary modules with 'pactl list short modules' and remove any \
                 'play_video_mix' entries with 'pactl unload-module <id>'.",
                errors.join("; ")
            )))
        }
    }
}

impl Drop for AudioRoute {
    fn drop(&mut self) {
        if !self.modules.is_empty() {
            let _ = self.cleanup();
        }
    }
}

fn run_pactl(args: &[&str]) -> Result<Output, AppError> {
    Command::new("pactl")
        .args(args)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|error| {
            AppError::failed(format!(
                "Could not run pactl: {error}. Install the PulseAudio client tools on Arch Linux \
                 with: sudo pacman -S libpulse"
            ))
        })
}

fn stderr_detail(output: &Output) -> String {
    let text = String::from_utf8_lossy(&output.stderr);
    let trimmed = text.trim();
    if trimmed.is_empty() {
        format!("pactl exited with {}", output.status)
    } else {
        trimmed.to_string()
    }
}

/// Verify that the PipeWire PulseAudio-compatible server answers.
pub fn check_audio_server() -> Result<(), AppError> {
    let output = run_pactl(&["info"])?;
    if output.status.success() {
        return Ok(());
    }
    Err(AppError::failed(format!(
        "Cannot reach the PipeWire PulseAudio-compatible server via pactl: {}.\n\
         Make sure PipeWire, WirePlumber and pipewire-pulse are running for your user:\n  \
         systemctl --user status pipewire pipewire-pulse wireplumber\n  \
         systemctl --user start pipewire pipewire-pulse wireplumber\n\
         On Arch Linux, install the audio stack with:\n  \
         sudo pacman -S --needed pipewire pipewire-pulse wireplumber libpulse",
        stderr_detail(&output)
    )))
}

fn get_default_device(argument: &str, kind: &str, example_tool: &str) -> Result<String, AppError> {
    let output = run_pactl(&[argument])?;
    if !output.status.success() {
        return Err(AppError::failed(format!(
            "No default audio {kind} is configured: {}.\n\
             Set an active {kind} as the default (for example with 'wpctl status' and \
             'wpctl set-default <id>', {example_tool}, or pavucontrol), then run play-video again.",
            stderr_detail(&output)
        )));
    }
    let name = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if name.is_empty() {
        return Err(AppError::failed(format!(
            "No default audio {kind} is configured.\n\
             Set an active {kind} as the default with '{example_tool}' or pavucontrol, then try again."
        )));
    }
    Ok(name)
}

/// Query the current default output (sink) name without changing it.
pub fn default_sink() -> Result<String, AppError> {
    get_default_device(
        "get-default-sink",
        "output",
        "pactl set-default-sink <name>",
    )
}

/// Query the current default input (source) name without changing it.
pub fn default_source() -> Result<String, AppError> {
    get_default_device(
        "get-default-source",
        "input",
        "pactl set-default-source <name>",
    )
}

/// Parse the second tab-separated column from `pactl list short ...` output.
fn parse_short_names(output: &str) -> Vec<String> {
    output
        .lines()
        .filter_map(|line| line.split('\t').nth(1))
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

fn list_short_names(kind: &str) -> Result<Vec<String>, AppError> {
    let output = run_pactl(&["list", "short", kind])?;
    if !output.status.success() {
        return Err(AppError::failed(format!(
            "Could not list PipeWire {kind} via pactl: {}",
            stderr_detail(&output)
        )));
    }
    Ok(parse_short_names(&String::from_utf8_lossy(&output.stdout)))
}

fn loaded_module_ids() -> Result<Vec<u32>, AppError> {
    let output = run_pactl(&["list", "short", "modules"])?;
    if !output.status.success() {
        return Err(AppError::failed(format!(
            "Could not list PipeWire modules via pactl: {}",
            stderr_detail(&output)
        )));
    }
    Ok(String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| line.split('\t').next())
        .filter_map(|id| id.trim().parse::<u32>().ok())
        .collect())
}

fn load_module(arguments: &[String]) -> Result<u32, AppError> {
    let mut args: Vec<&str> = Vec::with_capacity(arguments.len() + 1);
    args.push("load-module");
    args.extend(arguments.iter().map(String::as_str));

    let output = run_pactl(&args)?;
    if !output.status.success() {
        return Err(AppError::failed(format!(
            "pactl load-module {} failed: {}",
            arguments.first().map(String::as_str).unwrap_or("?"),
            stderr_detail(&output)
        )));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let id_text = stdout.trim();
    id_text.parse::<u32>().map_err(|_| {
        AppError::failed(format!(
            "pactl load-module returned an unexpected module ID: '{id_text}'"
        ))
    })
}

fn unload_module(id: u32) -> Result<(), AppError> {
    let id_text = id.to_string();
    let output = run_pactl(&["unload-module", &id_text])?;
    if output.status.success() {
        Ok(())
    } else {
        Err(AppError::failed(stderr_detail(&output)))
    }
}

/// Whether `pactl get-source-mute` says the default source is muted.
///
/// Unknown output or a failed command is treated as "not muted" so this
/// optional warning can never block a recording.
fn source_mute_reported_yes(output: &str) -> bool {
    output
        .split_whitespace()
        .last()
        .map(|word| word.eq_ignore_ascii_case("yes"))
        .unwrap_or(false)
}

fn default_source_is_muted() -> bool {
    match run_pactl(&["get-source-mute", "@DEFAULT_SOURCE@"]) {
        Ok(output) if output.status.success() => {
            source_mute_reported_yes(&String::from_utf8_lossy(&output.stdout))
        }
        _ => false,
    }
}

fn mix_sink_name() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    format!("play_video_mix_{}_{}", std::process::id(), nanos)
}

/// Create the temporary null sink and two loopbacks used when both system
/// and microphone audio are requested. On any failure, the local `AudioRoute`
/// drops and unloads everything that was loaded before returning the error.
fn create_mix_route(sink: &str, microphone: &str) -> Result<(AudioRoute, String), AppError> {
    let mut route = AudioRoute::default();
    let mix_sink = mix_sink_name();

    let null_sink_id = load_module(&[
        "module-null-sink".to_string(),
        format!("sink_name={mix_sink}"),
        format!("rate={AUDIO_SAMPLE_RATE}"),
        "channels=2".to_string(),
        "sink_properties=device.description=play-video-temporary-mix".to_string(),
    ])?;
    route.modules.push(null_sink_id);

    let system_monitor = format!("{sink}.monitor");
    let sources = [
        ("system audio", system_monitor.as_str()),
        ("microphone audio", microphone),
    ];
    for (label, source) in sources {
        let loopback_id = load_module(&[
            "module-loopback".to_string(),
            format!("source={source}"),
            format!("sink={mix_sink}"),
            format!("latency_msec={MIX_LATENCY_MS}"),
            "source_dont_move=true".to_string(),
            "sink_dont_move=true".to_string(),
        ])
        .map_err(|error| {
            AppError::failed(format!(
                "Could not route {label} from '{source}' into the temporary audio mixer: {error}.\n\
                 Check that the source is available with 'pactl list short sources' and that the \
                 PipeWire session is healthy, then try again."
            ))
        })?;
        route.modules.push(loopback_id);
    }

    let monitor_source = format!("{mix_sink}.monitor");
    let deadline = Instant::now() + MIX_WAIT_TIMEOUT;
    loop {
        let sources = list_short_names("sources")?;
        if sources.iter().any(|name| name == &monitor_source) {
            break;
        }
        if Instant::now() >= deadline {
            return Err(AppError::failed(format!(
                "The temporary audio mixer did not create '{monitor_source}' within {} seconds.\n\
                 Check the PipeWire session with 'pactl info' and 'pactl list short modules'.",
                MIX_WAIT_TIMEOUT.as_secs()
            )));
        }
        thread::sleep(MIX_POLL_INTERVAL);
    }

    Ok((route, monitor_source))
}

/// Prepare audio capture for the selected options.
///
/// With no audio selected this returns immediately without contacting
/// PipeWire. Any requested source is validated before a recording starts. If
/// a requested configuration cannot be created, an actionable error is
/// returned and all partially-created routing is cleaned up.
pub fn prepare(options: AudioOptions) -> Result<AudioPlan, AppError> {
    if !options.any_enabled() {
        return Ok(AudioPlan::none());
    }

    check_audio_server()?;

    let sink = if options.system {
        Some(default_sink()?)
    } else {
        None
    };
    let source = if options.microphone {
        Some(default_source()?)
    } else {
        None
    };

    let sinks = list_short_names("sinks")?;
    let sources = list_short_names("sources")?;
    let mut warnings = Vec::new();

    if let Some(sink) = &sink {
        if !sinks.iter().any(|name| name == sink) {
            return Err(AppError::failed(format!(
                "The default audio output '{sink}' is not available.\n\
                 Select an active output as default (for example with 'wpctl status' and \
                 'wpctl set-default <id>', 'pactl set-default-sink <name>', or pavucontrol), \
                 then run play-video again."
            )));
        }
        let monitor = format!("{sink}.monitor");
        if !sources.iter().any(|name| name == &monitor) {
            return Err(AppError::failed(format!(
                "The default audio output '{sink}' does not expose its monitor source '{monitor}'. \
                 Check 'pactl list short sources' and your PipeWire/WirePlumber setup, then try again."
            )));
        }
    }

    if let Some(source) = &source {
        if !sources.iter().any(|name| name == source) {
            return Err(AppError::failed(format!(
                "The default audio input '{source}' is not available.\n\
                 Select an active input as default (for example with 'wpctl status' and \
                 'wpctl set-default <id>', 'pactl set-default-source <name>', or pavucontrol), \
                 then run play-video again."
            )));
        }
        if default_source_is_muted() {
            warnings.push(format!(
                "The default microphone '{source}' is currently muted, so microphone audio will be \
                 silent. Unmute it in your audio mixer (for example pavucontrol) if you want sound."
            ));
        }
    }

    let mut route = None;
    let capture_source = match (sink, source) {
        // Capture the default output's monitor directly.
        (Some(sink), None) => format!("{sink}.monitor"),
        // Capture the default microphone directly.
        (None, Some(source)) => source,
        // Mix both requested sources into one synchronized track.
        (Some(sink), Some(source)) => {
            let (created_route, monitor_source) = create_mix_route(&sink, &source)?;
            route = Some(created_route);
            monitor_source
        }
        (None, None) => unreachable!("audio options were checked above"),
    };

    Ok(AudioPlan {
        capture_source: Some(capture_source),
        route,
        warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_pactl_short_output() {
        let text = "54\talsa_output.hdmi.monitor\tPipeWire\ts32le 2ch 48000Hz\tSUSPENDED\n\
                    57\talsa_output.analog.monitor\tPipeWire\ts32le 2ch 48000Hz\tRUNNING\n\
                    malformed line without tabs\n";
        assert_eq!(
            parse_short_names(text),
            vec![
                "alsa_output.hdmi.monitor".to_string(),
                "alsa_output.analog.monitor".to_string(),
            ]
        );
        assert!(parse_short_names("").is_empty());
    }

    #[test]
    fn parses_mute_state_conservatively() {
        assert!(source_mute_reported_yes("Mute: yes\n"));
        assert!(source_mute_reported_yes("Mute: YES"));
        assert!(!source_mute_reported_yes("Mute: no\n"));
        assert!(!source_mute_reported_yes(""));
    }

    #[test]
    fn audio_options_cover_all_four_combinations() {
        let none = AudioOptions {
            system: false,
            microphone: false,
        };
        let system = AudioOptions {
            system: true,
            microphone: false,
        };
        let microphone = AudioOptions {
            system: false,
            microphone: true,
        };
        let both = AudioOptions {
            system: true,
            microphone: true,
        };
        assert!(!none.any_enabled());
        assert!(system.any_enabled());
        assert!(microphone.any_enabled());
        assert!(both.any_enabled());
    }

    #[test]
    fn mix_sink_names_are_valid_and_unique_enough() {
        let first = mix_sink_name();
        let second = mix_sink_name();
        assert!(first.starts_with("play_video_mix_"));
        assert!(first
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || character == '_'));
        assert_ne!(first, second);
    }
}
