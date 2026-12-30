//! Black-box checks for the installed command-line surface and preflight
//! failures. Interactive Wayland capture is covered by the manual checklist in
//! README.md because it needs a live Hyprland session and pointer input.

use std::process::{Command, Output, Stdio};

fn binary() -> &'static str {
    env!("CARGO_BIN_EXE_play-video")
}

fn run_with_empty_env(arguments: &[&str]) -> Output {
    Command::new(binary())
        .args(arguments)
        .env_clear()
        .stdin(Stdio::null())
        .output()
        .expect("run play-video")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn help_works_without_any_environment_and_exits_zero() {
    let output = run_with_empty_env(&["--help"]);
    assert!(output.status.success());
    let stdout = text(&output.stdout);
    assert!(stdout.starts_with("play-video "));
    assert!(stdout.contains("Record system audio? [Y/n]"));
    assert!(stdout.contains("Record microphone audio? [y/N]"));
    assert!(stdout.contains("sudo pacman -S --needed"));
    assert!(text(&output.stderr).is_empty());
}

#[test]
fn version_prints_exact_command_name_and_exits_zero() {
    for flag in ["--version", "-V"] {
        let output = run_with_empty_env(&[flag]);
        assert!(output.status.success());
        assert_eq!(
            text(&output.stdout),
            format!("play-video {}\n", env!("CARGO_PKG_VERSION"))
        );
        assert!(text(&output.stderr).is_empty());
    }
}

#[test]
fn unknown_option_is_a_usage_error() {
    let output = run_with_empty_env(&["--definitely-not-an-option"]);
    assert_eq!(output.status.code(), Some(2));
    let stderr = text(&output.stderr);
    assert!(stderr.contains("unknown option '--definitely-not-an-option'"));
    assert!(stderr.contains("Try 'play-video --help'"));
    assert!(text(&output.stdout).is_empty());
}

#[test]
fn refuses_to_run_outside_hyprland_wayland() {
    let output = Command::new(binary())
        .env_clear()
        .stdin(Stdio::null())
        .output()
        .expect("run play-video");
    assert_eq!(output.status.code(), Some(1));
    let stderr = text(&output.stderr);
    assert!(stderr.contains("Hyprland Wayland session"));
    assert!(stderr.contains("X11 and XWayland sessions are not supported"));
    assert!(text(&output.stdout).is_empty());
}

#[test]
fn rejects_non_wayland_session_type() {
    let output = Command::new(binary())
        .env_clear()
        .env("HYPRLAND_INSTANCE_SIGNATURE", "test-signature")
        .env("WAYLAND_DISPLAY", "wayland-test")
        .env("XDG_SESSION_TYPE", "x11")
        .stdin(Stdio::null())
        .output()
        .expect("run play-video");
    assert_eq!(output.status.code(), Some(1));
    let stderr = text(&output.stderr);
    assert!(stderr.contains("native Wayland session"));
    assert!(stderr.contains("XDG_SESSION_TYPE is 'x11'"));
}

#[test]
fn missing_dependencies_are_named_with_arch_install_command() {
    let output = Command::new(binary())
        .env_clear()
        .env("PATH", "/nonexistent-play-video-test-bin")
        .env("HYPRLAND_INSTANCE_SIGNATURE", "test-signature")
        .env("WAYLAND_DISPLAY", "wayland-test")
        .env("XDG_SESSION_TYPE", "wayland")
        .stdin(Stdio::null())
        .output()
        .expect("run play-video");
    assert_eq!(output.status.code(), Some(1));
    let stderr = text(&output.stderr);
    assert!(stderr.contains("Missing required commands"));
    assert!(stderr.contains("wf-recorder (package: wf-recorder)"));
    assert!(stderr.contains("slurp (package: slurp)"));
    assert!(stderr.contains("hyprctl (package: hyprland)"));
    assert!(stderr.contains("pactl (package: libpulse)"));
    assert!(stderr.contains("sudo pacman -S --needed hyprland libpulse slurp wf-recorder"));
    assert!(text(&output.stdout).is_empty());
}
