//! Startup dependency checks and helpful Arch Linux installation hints.

use std::env;
use std::ffi::OsStr;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use crate::error::AppError;

/// A required command and the Arch Linux package that provides it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RequiredTool {
    pub command: &'static str,
    pub package: &'static str,
}

/// Commands that must exist before the interactive workflow can run.
///
/// `ffmpeg` is not invoked directly: wf-recorder links against FFmpeg's
/// libraries for libx264 and AAC encoding, and the Arch wf-recorder package
/// pulls in the matching FFmpeg libraries automatically.
pub const REQUIRED_TOOLS: &[RequiredTool] = &[
    RequiredTool {
        command: "wf-recorder",
        package: "wf-recorder",
    },
    RequiredTool {
        command: "slurp",
        package: "slurp",
    },
    RequiredTool {
        command: "hyprctl",
        package: "hyprland",
    },
    RequiredTool {
        command: "pactl",
        package: "libpulse",
    },
];

fn is_executable_file(path: &Path) -> bool {
    match fs::metadata(path) {
        Ok(metadata) => metadata.is_file() && metadata.permissions().mode() & 0o111 != 0,
        Err(_) => false,
    }
}

/// Search a PATH-style list for an executable regular file.
///
/// Separate from [`find_executable`] so tests can supply a synthetic PATH
/// without mutating the process environment.
pub fn find_executable_in_path(name: &str, path_var: &OsStr) -> Option<PathBuf> {
    if name.is_empty() || name.contains('/') {
        return None;
    }

    for directory in env::split_paths(path_var) {
        let directory = if directory.as_os_str().is_empty() {
            PathBuf::from(".")
        } else {
            directory
        };
        let candidate = directory.join(name);
        if is_executable_file(&candidate) {
            return Some(candidate);
        }
    }
    None
}

/// Search the current process PATH for `name`.
pub fn find_executable(name: &str) -> Option<PathBuf> {
    let path_var = env::var_os("PATH").unwrap_or_default();
    find_executable_in_path(name, &path_var)
}

/// Format an actionable error for missing commands, including the exact
/// `pacman` command for Arch Linux.
pub fn missing_tools_message(missing: &[&RequiredTool]) -> String {
    let list = missing
        .iter()
        .map(|tool| format!("{} (package: {})", tool.command, tool.package))
        .collect::<Vec<_>>()
        .join(", ");
    let mut packages = missing.iter().map(|tool| tool.package).collect::<Vec<_>>();
    packages.sort_unstable();
    packages.dedup();

    format!(
        "Missing required command{}: {list}.\n\
         Install {} on Arch Linux with:\n  \
         sudo pacman -S --needed {}",
        if missing.len() == 1 { "" } else { "s" },
        if missing.len() == 1 { "it" } else { "them" },
        packages.join(" ")
    )
}

/// Verify that every required executable is available in PATH.
pub fn check_required_tools() -> Result<(), AppError> {
    check_required_tools_with(|name| find_executable(name).is_some())
}

fn check_required_tools_with<F>(exists: F) -> Result<(), AppError>
where
    F: Fn(&str) -> bool,
{
    let missing: Vec<&RequiredTool> = REQUIRED_TOOLS
        .iter()
        .filter(|tool| !exists(tool.command))
        .collect();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(AppError::failed(missing_tools_message(&missing)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = env::temp_dir().join(format!(
            "play-video-deps-test-{tag}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn finds_executable_files_on_supplied_path() {
        let root = unique_temp_dir("find");
        let bin_a = root.join("a");
        let bin_b = root.join("b");
        fs::create_dir_all(&bin_a).unwrap();
        fs::create_dir_all(&bin_b).unwrap();

        let tool = bin_b.join("wf-recorder");
        fs::write(&tool, b"#!/bin/sh\n").unwrap();
        fs::set_permissions(&tool, fs::Permissions::from_mode(0o755)).unwrap();

        let not_executable = bin_a.join("slurp");
        fs::write(&not_executable, b"data").unwrap();
        fs::set_permissions(&not_executable, fs::Permissions::from_mode(0o644)).unwrap();

        // A directory with the right name must not count.
        fs::create_dir(bin_a.join("hyprctl")).unwrap();

        let path_var = env::join_paths([&bin_a, &bin_b]).unwrap();
        assert_eq!(
            find_executable_in_path("wf-recorder", &path_var),
            Some(tool)
        );
        assert_eq!(find_executable_in_path("slurp", &path_var), None);
        assert_eq!(find_executable_in_path("hyprctl", &path_var), None);
        assert_eq!(find_executable_in_path("pactl", &path_var), None);
        assert_eq!(find_executable_in_path("", &path_var), None);
        assert_eq!(find_executable_in_path("../wf-recorder", &path_var), None);

        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn missing_tool_message_names_commands_packages_and_pacman() {
        let missing = [&REQUIRED_TOOLS[0], &REQUIRED_TOOLS[1]];
        let message = missing_tools_message(&missing);
        assert!(message.contains("wf-recorder (package: wf-recorder)"));
        assert!(message.contains("slurp (package: slurp)"));
        assert!(message.contains("sudo pacman -S --needed slurp wf-recorder"));
    }

    #[test]
    fn single_missing_tool_message_uses_singular_wording() {
        let missing = [&REQUIRED_TOOLS[2]];
        let message = missing_tools_message(&missing);
        assert!(message.contains("Missing required command: hyprctl (package: hyprland)"));
        assert!(message.contains("sudo pacman -S --needed hyprland"));
        assert!(!message.contains("hyprctl hyprctl"));
    }

    #[test]
    fn aggregated_check_reports_every_missing_tool() {
        let err = check_required_tools_with(|name| name == "slurp").unwrap_err();
        let message = err.to_string();
        assert!(message.contains("wf-recorder"));
        assert!(message.contains("hyprctl"));
        assert!(message.contains("pactl"));
        assert!(!message.contains("(package: slurp)"));
        assert!(message.contains("sudo pacman -S --needed hyprland libpulse wf-recorder"));
    }

    #[test]
    fn aggregated_check_passes_when_all_tools_exist() {
        assert!(check_required_tools_with(|_| true).is_ok());
    }
}
