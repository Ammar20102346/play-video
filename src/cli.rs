//! Command-line argument parsing and help/version text.

use std::ffi::OsString;

/// What `play-video` should do after parsing arguments.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CliAction {
    Run,
    Help,
    Version,
}

/// Parse command-line arguments (excluding argv[0]).
pub fn parse<I>(arguments: I) -> Result<CliAction, String>
where
    I: IntoIterator<Item = OsString>,
{
    let arguments: Vec<OsString> = arguments.into_iter().collect();
    let Some(first) = arguments.first() else {
        return Ok(CliAction::Run);
    };

    let action = match first.to_str() {
        Some("-h" | "--help") => CliAction::Help,
        Some("-V" | "--version") => CliAction::Version,
        Some(argument) if argument.starts_with('-') => {
            return Err(format!("unknown option '{argument}'"));
        }
        Some(argument) => {
            return Err(format!("unexpected argument '{argument}'"));
        }
        None => return Err("arguments must be valid UTF-8".to_string()),
    };

    if arguments.len() > 1 {
        let extra = arguments[1].to_string_lossy();
        return Err(format!(
            "unexpected argument '{extra}' after '{}'",
            first.to_string_lossy()
        ));
    }

    Ok(action)
}

/// The `play-video --version` line.
pub fn version_text() -> String {
    format!("{} {}", env!("CARGO_PKG_NAME"), env!("CARGO_PKG_VERSION"))
}

/// The `play-video --help` text.
pub fn help_text() -> String {
    format!(
        "\
{name} {version}
Record your Hyprland Wayland screen to a playable MP4 with optional audio.

USAGE:
    {name} [OPTIONS]

OPTIONS:
    -h, --help       Show this help and exit
    -V, --version    Show the version and exit

With no options, {name} starts the interactive workflow:

  1. Select a capture mode:
       1) Region       Drag a rectangle with slurp (Esc cancels).
       2) Full screen  With multiple monitors, click the monitor to record.
                       With one monitor it is selected automatically.
       3) Window       Click a window; its visible screen geometry is recorded.
                       Esc cancels any mouse selection.

  2. Answer two independent audio questions (both are always asked):
       Record system audio? [Y/n]      Enter means Yes.
       Record microphone audio? [y/N]  Enter means No.
     Answers y, yes, n and no are accepted case-insensitively. Invalid input
     is re-prompted. System audio is the monitor of the current default
     output; microphone audio is the current default input.

  3. Recording starts. Press Ctrl+C (or send SIGTERM) to stop. The recorder is
     asked to finalize the MP4, temporary audio routing is removed, and the
     finished file is published only if it exists and is non-empty.

OUTPUT:
    ~/Videos/play-video/YYYY-MM-DD_HH-MM-SS.mp4
    If the name exists, _1, _2, ... is inserted before .mp4.

RECORDING DEFAULTS:
    Video: H.264 (libx264), CRF 20, preset veryfast, 30 fps, MP4 container
    Audio: AAC stereo, 48 kHz, whenever system or microphone audio is enabled
    Both sources together are mixed into one audio track through a
    temporary PipeWire virtual sink that is unloaded when recording ends.

SYSTEM REQUIREMENTS:
    - A native Hyprland Wayland session (X11/XWayland is not supported)
    - wf-recorder, slurp, hyprctl, pactl
    - PipeWire with pipewire-pulse for any audio recording
    - On Arch Linux install dependencies with:
        sudo pacman -S --needed hyprland wf-recorder slurp ffmpeg libpulse pipewire pipewire-pulse wireplumber

NOTES:
    - Run {name} from an interactive terminal inside Hyprland so slurp can
      capture the pointer for mouse selection.
    - {name} never changes persistent default audio devices or PipeWire
      configuration. Muting/unmuting the default microphone is left to you.
    - Overlapping windows are resolved with Hyprland's focus history plus
      stacking rules because Hyprland does not expose a raw z-order.
    - Exit status is 0 after a saved recording or a cancelled selection,
      1 on failure, 2 for invalid command-line usage, and 128+signal if a
      signal arrives before recording starts.

See README.md for installation, verification and troubleshooting guidance.
",
        name = env!("CARGO_PKG_NAME"),
        version = env!("CARGO_PKG_VERSION")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;

    fn args(values: &[&str]) -> Vec<OsString> {
        values.iter().map(OsString::from).collect()
    }

    #[test]
    fn no_arguments_starts_the_interactive_workflow() {
        assert_eq!(parse(Vec::<OsString>::new()).unwrap(), CliAction::Run);
    }

    #[test]
    fn recognises_help_and_version_flags() {
        assert_eq!(parse(args(&["--help"])).unwrap(), CliAction::Help);
        assert_eq!(parse(args(&["-h"])).unwrap(), CliAction::Help);
        assert_eq!(parse(args(&["--version"])).unwrap(), CliAction::Version);
        assert_eq!(parse(args(&["-V"])).unwrap(), CliAction::Version);
    }

    #[test]
    fn rejects_unknown_options_and_positional_arguments() {
        let error = parse(args(&["--bogus"])).unwrap_err();
        assert!(error.contains("unknown option '--bogus'"));
        let error = parse(args(&["record"])).unwrap_err();
        assert!(error.contains("unexpected argument 'record'"));
        let error = parse(args(&["--help", "extra"])).unwrap_err();
        assert!(error.contains("unexpected argument 'extra'"));
    }

    #[test]
    fn version_text_has_exact_command_name() {
        assert_eq!(
            version_text(),
            format!("play-video {}", env!("CARGO_PKG_VERSION"))
        );
    }

    #[test]
    fn help_documents_prompts_defaults_output_and_install_command() {
        let help = help_text();
        assert!(help.starts_with("play-video "));
        assert!(help.contains("USAGE:"));
        assert!(help.contains("Record system audio? [Y/n]"));
        assert!(help.contains("Record microphone audio? [y/N]"));
        assert!(help.contains("Select a capture mode:"));
        assert!(help.contains("~/Videos/play-video/YYYY-MM-DD_HH-MM-SS.mp4"));
        assert!(help.contains("sudo pacman -S --needed"));
        assert!(help.contains("Ctrl+C"));
        assert!(help.contains("Esc cancels"));
    }
}
