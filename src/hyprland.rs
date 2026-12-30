//! Hyprland IPC integration through `hyprctl -j`.
//!
//! Hyprland's JSON output gives monitor layout and window geometry. Window
//! selection uses the slurp click point plus these structures: only windows
//! on a currently visible workspace (or the active special workspace, or a
//! pinned window) are eligible.

use std::env;
use std::ffi::OsString;
use std::process::{Command, Stdio};

use serde::Deserialize;

use crate::error::AppError;
use crate::geometry::{fit_geometry_to_monitor, logical_monitor_bounds, Geometry};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkspaceRef {
    pub id: Option<i64>,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Monitor {
    pub id: i32,
    pub name: String,
    pub pixel_width: u32,
    pub pixel_height: u32,
    pub scale: f64,
    pub transform: u8,
    /// Logical layout rectangle used by slurp and wf-recorder geometry.
    pub bounds: Geometry,
    pub active_workspace: WorkspaceRef,
    pub special_workspace: WorkspaceRef,
    pub focused: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Window {
    pub address: String,
    pub title: String,
    pub class: String,
    pub at: (i32, i32),
    pub size: (i32, i32),
    pub workspace: WorkspaceRef,
    pub monitor_id: i32,
    pub mapped: bool,
    pub hidden: bool,
    pub suspended: bool,
    pub floating: bool,
    pub pinned: bool,
    pub fullscreen: i32,
    pub focus_history_id: i32,
}

impl Window {
    /// Raw window rectangle, before clipping to the monitor and snapping to
    /// even dimensions. Returns `None` for degenerate or overflowing sizes.
    pub fn raw_geometry(&self) -> Option<Geometry> {
        let width = u32::try_from(self.size.0).ok()?;
        let height = u32::try_from(self.size.1).ok()?;
        Geometry::new(self.at.0, self.at.1, width, height).ok()
    }

    /// Human-friendly label for diagnostics.
    pub fn display_name(&self) -> String {
        if !self.title.trim().is_empty() {
            self.title.trim().to_string()
        } else if !self.class.trim().is_empty() {
            self.class.trim().to_string()
        } else {
            self.address.clone()
        }
    }

    fn is_on_visible_workspace(&self, monitor: &Monitor) -> bool {
        // Pinned windows stay visible on their monitor across workspaces.
        if self.pinned {
            return true;
        }

        let special_visible = !monitor.special_workspace.name.is_empty()
            && self.workspace.name == monitor.special_workspace.name;
        if special_visible {
            return true;
        }

        !self.workspace.name.is_empty() && self.workspace.name == monitor.active_workspace.name
    }

    /// Higher tuples win. Hyprland does not expose an explicit z-order, so this
    /// mirrors the usual stacking rules: special workspace above fullscreen,
    /// fullscreen above pinned, pinned above floating, floating above tiled,
    /// then the most recently focused window (`focusHistoryID` closest to 0).
    fn stacking_key(&self, monitor: &Monitor) -> (u8, u8, u8, u8, i64) {
        let special = u8::from(
            !monitor.special_workspace.name.is_empty()
                && self.workspace.name == monitor.special_workspace.name,
        );
        let fullscreen = u8::from(self.fullscreen >= 2);
        let pinned = u8::from(self.pinned);
        let floating = u8::from(self.floating);
        let focus = if self.focus_history_id >= 0 {
            -i64::from(self.focus_history_id)
        } else {
            i64::MIN
        };
        (special, fullscreen, pinned, floating, focus)
    }
}

#[derive(Debug, Default, Deserialize)]
struct RawWorkspace {
    #[serde(default)]
    id: Option<i64>,
    #[serde(default)]
    name: String,
}

impl From<RawWorkspace> for WorkspaceRef {
    fn from(raw: RawWorkspace) -> Self {
        Self {
            id: raw.id,
            name: raw.name,
        }
    }
}

#[derive(Debug, Deserialize)]
struct RawMonitor {
    #[serde(default)]
    id: i32,
    #[serde(default)]
    name: String,
    #[serde(default)]
    width: u32,
    #[serde(default)]
    height: u32,
    #[serde(default)]
    x: i32,
    #[serde(default)]
    y: i32,
    #[serde(default = "default_scale")]
    scale: f64,
    #[serde(default)]
    transform: u8,
    #[serde(default)]
    disabled: bool,
    #[serde(default, rename = "activeWorkspace")]
    active_workspace: RawWorkspace,
    #[serde(default, rename = "specialWorkspace")]
    special_workspace: RawWorkspace,
    #[serde(default)]
    focused: bool,
}

fn default_scale() -> f64 {
    1.0
}

fn default_monitor_id() -> i32 {
    -1
}

fn default_focus_history() -> i32 {
    i32::MAX
}

#[derive(Debug, Deserialize)]
struct RawWindow {
    #[serde(default)]
    address: String,
    #[serde(default)]
    mapped: bool,
    #[serde(default)]
    hidden: bool,
    #[serde(default)]
    suspended: bool,
    #[serde(default)]
    at: [i32; 2],
    #[serde(default)]
    size: [i32; 2],
    #[serde(default)]
    workspace: RawWorkspace,
    #[serde(default)]
    floating: bool,
    #[serde(default = "default_monitor_id")]
    monitor: i32,
    #[serde(default)]
    class: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    pinned: bool,
    #[serde(default)]
    fullscreen: i32,
    #[serde(default = "default_focus_history", rename = "focusHistoryID")]
    focus_history_id: i32,
}

/// Parse `hyprctl -j monitors` output. Disabled and zero-sized monitors are
/// filtered out. Pure function so it can be unit tested without a compositor.
pub fn parse_monitors_json(json: &str) -> Result<Vec<Monitor>, String> {
    let raw: Vec<RawMonitor> =
        serde_json::from_str(json).map_err(|error| format!("invalid monitor JSON: {error}"))?;
    let mut monitors = Vec::with_capacity(raw.len());
    for item in raw {
        if item.disabled || item.width == 0 || item.height == 0 || item.name.is_empty() {
            continue;
        }
        let bounds = logical_monitor_bounds(
            item.x,
            item.y,
            item.width,
            item.height,
            item.scale,
            item.transform,
        )
        .map_err(|error| format!("monitor '{}': {error}", item.name))?;
        monitors.push(Monitor {
            id: item.id,
            name: item.name,
            pixel_width: item.width,
            pixel_height: item.height,
            scale: item.scale,
            transform: item.transform,
            bounds,
            active_workspace: item.active_workspace.into(),
            special_workspace: item.special_workspace.into(),
            focused: item.focused,
        });
    }
    Ok(monitors)
}

/// Parse `hyprctl -j clients` output.
pub fn parse_clients_json(json: &str) -> Result<Vec<Window>, String> {
    let raw: Vec<RawWindow> =
        serde_json::from_str(json).map_err(|error| format!("invalid client JSON: {error}"))?;
    Ok(raw
        .into_iter()
        .map(|item| Window {
            address: item.address,
            title: item.title,
            class: item.class,
            at: (item.at[0], item.at[1]),
            size: (item.size[0], item.size[1]),
            workspace: item.workspace.into(),
            monitor_id: item.monitor,
            mapped: item.mapped,
            hidden: item.hidden,
            suspended: item.suspended,
            floating: item.floating,
            pinned: item.pinned,
            fullscreen: item.fullscreen,
            focus_history_id: item.focus_history_id,
        })
        .collect())
}

fn run_hyprctl(args: &[&str]) -> Result<String, AppError> {
    let output = Command::new("hyprctl")
        .args(args)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|error| {
            AppError::failed(format!(
                "Could not run hyprctl: {error}. Install Hyprland with: sudo pacman -S hyprland"
            ))
        })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let detail = stderr.trim();
        return Err(AppError::failed(format!(
            "Could not query Hyprland with 'hyprctl {}'{}.\n\
             Make sure play-video is running inside the Hyprland session that owns this terminal \
             (check HYPRLAND_INSTANCE_SIGNATURE and WAYLAND_DISPLAY).",
            args.join(" "),
            if detail.is_empty() {
                String::new()
            } else {
                format!(": {detail}")
            }
        )));
    }

    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Query and parse all active monitors from the running Hyprland instance.
pub fn fetch_monitors() -> Result<Vec<Monitor>, AppError> {
    let json = run_hyprctl(&["-j", "monitors"])?;
    let monitors = parse_monitors_json(&json).map_err(|error| {
        AppError::failed(format!(
            "Could not understand Hyprland's monitor list: {error}"
        ))
    })?;
    if monitors.is_empty() {
        return Err(AppError::failed(
            "Hyprland reported no active monitors. Check your display configuration with \
             'hyprctl monitors' and try again.",
        ));
    }
    Ok(monitors)
}

/// Query and parse all mapped windows from the running Hyprland instance.
pub fn fetch_windows() -> Result<Vec<Window>, AppError> {
    let json = run_hyprctl(&["-j", "clients"])?;
    parse_clients_json(&json).map_err(|error| {
        AppError::failed(format!(
            "Could not understand Hyprland's window list: {error}"
        ))
    })
}

/// Check the environment variables that identify a Hyprland Wayland session.
///
/// A closure is used instead of reading `std::env` directly so the validation
/// can be tested deterministically.
pub fn check_session_vars<F>(lookup: F) -> Result<(), AppError>
where
    F: Fn(&str) -> Option<OsString>,
{
    let non_empty = |key: &str| {
        lookup(key)
            .map(|value| !value.to_string_lossy().trim().is_empty())
            .unwrap_or(false)
    };

    if !non_empty("HYPRLAND_INSTANCE_SIGNATURE") || !non_empty("WAYLAND_DISPLAY") {
        return Err(AppError::failed(
            "play-video must run inside a Hyprland Wayland session \
             (HYPRLAND_INSTANCE_SIGNATURE and WAYLAND_DISPLAY are not both set).\n\
             Start Hyprland, open a terminal inside it, and run play-video again. \
             X11 and XWayland sessions are not supported.",
        ));
    }

    if let Some(session_type) = lookup("XDG_SESSION_TYPE") {
        let session_type = session_type.to_string_lossy();
        let session_type = session_type.trim();
        if !session_type.is_empty() && !session_type.eq_ignore_ascii_case("wayland") {
            return Err(AppError::failed(format!(
                "play-video requires a native Wayland session, but XDG_SESSION_TYPE is \
                 '{session_type}'. Log into a Hyprland Wayland session and try again."
            )));
        }
    }

    Ok(())
}

/// Validate the current process environment for Hyprland/Wayland.
pub fn check_session_environment() -> Result<(), AppError> {
    check_session_vars(|key| env::var_os(key))
}

/// Return the monitor a window belongs to, if it is still present.
pub fn monitor_for_window<'a>(window: &Window, monitors: &'a [Monitor]) -> Option<&'a Monitor> {
    monitors
        .iter()
        .find(|monitor| monitor.id == window.monitor_id)
}

/// Find the top-most visible window containing the global logical point
/// `(x, y)`. Returns `None` if no eligible window is under the pointer.
pub fn pick_window_at<'a>(
    windows: &'a [Window],
    monitors: &[Monitor],
    x: i32,
    y: i32,
) -> Option<&'a Window> {
    windows
        .iter()
        .filter_map(|window| {
            if !window.mapped || window.hidden || window.suspended {
                return None;
            }
            let monitor = monitor_for_window(window, monitors)?;
            if !window.is_on_visible_workspace(monitor) {
                return None;
            }
            let rect = window.raw_geometry()?;
            if !rect.contains(i64::from(x), i64::from(y)) {
                return None;
            }
            Some((window.stacking_key(monitor), window))
        })
        .max_by_key(|(key, _)| *key)
        .map(|(_, window)| window)
}

/// Compute the recordable geometry for a chosen window: clip it to its
/// monitor and trim to even dimensions.
pub fn window_capture_geometry(window: &Window, monitors: &[Monitor]) -> Result<Geometry, String> {
    let monitor = monitor_for_window(window, monitors)
        .ok_or_else(|| "the window's monitor is no longer available".to_string())?;
    let raw = window
        .raw_geometry()
        .ok_or_else(|| "the window has an invalid geometry".to_string())?;
    fit_geometry_to_monitor(raw, monitor.bounds)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MONITORS_JSON: &str = r#"[
      {
        "id": 0, "name": "HDMI-A-1", "width": 2560, "height": 1440,
        "x": 0, "y": 0, "scale": 1.0, "transform": 0, "disabled": false,
        "activeWorkspace": {"id": 2, "name": "2"},
        "specialWorkspace": {"address": "", "type": "", "name": ""},
        "focused": true
      },
      {
        "id": 1, "name": "DP-1", "width": 1920, "height": 1080,
        "x": -1920, "y": 0, "scale": 1.0, "transform": 0, "disabled": false,
        "activeWorkspace": {"id": 3, "name": "3"},
        "specialWorkspace": {"name": "special:scratch"},
        "focused": false
      },
      {
        "id": 2, "name": "OFF", "width": 1920, "height": 1080,
        "x": 0, "y": 0, "scale": 1.0, "transform": 0, "disabled": true,
        "activeWorkspace": {"name": "1"}, "specialWorkspace": {"name": ""}
      }
    ]"#;

    fn monitors() -> Vec<Monitor> {
        parse_monitors_json(MONITORS_JSON).unwrap()
    }

    fn client(
        address: &str,
        workspace: &str,
        monitor: i32,
        at: (i32, i32),
        size: (i32, i32),
        focus_history_id: i32,
    ) -> Window {
        Window {
            address: address.to_string(),
            title: format!("Window {address}"),
            class: "test".to_string(),
            at,
            size,
            workspace: WorkspaceRef {
                id: None,
                name: workspace.to_string(),
            },
            monitor_id: monitor,
            mapped: true,
            hidden: false,
            suspended: false,
            floating: false,
            pinned: false,
            fullscreen: 0,
            focus_history_id,
        }
    }

    #[test]
    fn parses_and_filters_monitors() {
        let parsed = monitors();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].name, "HDMI-A-1");
        assert_eq!(parsed[0].bounds, Geometry::new(0, 0, 2560, 1440).unwrap());
        assert_eq!(
            parsed[1].bounds,
            Geometry::new(-1920, 0, 1920, 1080).unwrap()
        );
        assert_eq!(parsed[1].special_workspace.name, "special:scratch");
        assert!(parsed[0].focused);
    }

    #[test]
    fn parses_clients_from_hyprland_format() {
        let json = r#"[
          {
            "address": "0x55b04b57c6a0", "mapped": true, "hidden": false,
            "visible": true, "acceptsInput": true, "at": [72, 12], "size": [2476, 1416],
            "workspace": {"id": 2, "name": "2"}, "floating": false, "monitor": 0,
            "class": "zen", "title": "Browser", "pinned": false, "fullscreen": 0,
            "focusHistoryID": 1
          },
          {
            "address": "0x55b04b63ea90", "mapped": true, "hidden": false,
            "visible": true, "acceptsInput": true, "at": [0, 0], "size": [2560, 1440],
            "workspace": {"name": "special:scratch"}, "floating": true, "monitor": 0,
            "class": "scratch", "title": "Scratch", "pinned": true, "fullscreen": 2,
            "focusHistoryID": 0
          }
        ]"#;
        let windows = parse_clients_json(json).unwrap();
        assert_eq!(windows.len(), 2);
        assert_eq!(windows[0].at, (72, 12));
        assert_eq!(windows[0].size, (2476, 1416));
        assert_eq!(windows[0].workspace.name, "2");
        assert_eq!(windows[0].focus_history_id, 1);
        assert!(windows[1].pinned);
        assert_eq!(windows[1].workspace.id, None);
        assert_eq!(windows[1].display_name(), "Scratch");
    }

    #[test]
    fn picks_visible_window_and_ignores_other_workspaces() {
        let monitors = monitors();
        let hidden_ws = client("0x1", "1", 0, (0, 0), (2560, 1440), 0);
        let top = client("0x2", "2", 0, (100, 100), (800, 600), 1);
        let left = client("0x3", "3", 1, (-1920, 100), (800, 600), 0);
        let windows = vec![hidden_ws, top, left];

        // Window on inactive workspace 1 must not shadow workspace 2.
        assert_eq!(
            pick_window_at(&windows, &monitors, 200, 200).map(|w| w.address.as_str()),
            Some("0x2")
        );
        // Negative monitor coordinates must work.
        assert_eq!(
            pick_window_at(&windows, &monitors, -1800, 200).map(|w| w.address.as_str()),
            Some("0x3")
        );
        assert!(pick_window_at(&windows, &monitors, 2000, 1200).is_none());
    }

    #[test]
    fn stacking_prefers_special_fullscreen_pinned_floating_then_focus() {
        let monitors = monitors();
        let tiled_focused = client("0xtiled", "3", 1, (-1920, 0), (1920, 1080), 0);
        let floating_unfocused = Window {
            floating: true,
            focus_history_id: 5,
            ..client("0xfloat", "3", 1, (-1000, 100), (500, 500), 5)
        };
        let pinned = Window {
            pinned: true,
            ..client("0xpin", "3", 1, (-1000, 100), (500, 500), 9)
        };
        let fullscreen = Window {
            fullscreen: 2,
            ..client("0xfull", "3", 1, (-1920, 0), (1920, 1080), 8)
        };
        let special = client("0xspec", "special:scratch", 1, (-1000, 100), (500, 500), 7);

        let windows = vec![
            tiled_focused.clone(),
            floating_unfocused.clone(),
            pinned.clone(),
            fullscreen.clone(),
            special.clone(),
        ];
        // Inside every candidate's area, the top of the stack is special.
        assert_eq!(
            pick_window_at(&windows, &monitors, -900, 200)
                .unwrap()
                .address,
            "0xspec"
        );

        // Without the special workspace, fullscreen wins.
        let without_special: Vec<Window> = windows
            .iter()
            .filter(|w| w.address != "0xspec")
            .cloned()
            .collect();
        assert_eq!(
            pick_window_at(&without_special, &monitors, -900, 200)
                .unwrap()
                .address,
            "0xfull"
        );

        // Without fullscreen, pinned wins over floating and tiled.
        let without_fullscreen: Vec<Window> = without_special
            .iter()
            .filter(|w| w.address != "0xfull")
            .cloned()
            .collect();
        assert_eq!(
            pick_window_at(&without_fullscreen, &monitors, -900, 200)
                .unwrap()
                .address,
            "0xpin"
        );

        // Without pinned/fullscreen/special, floating wins over focused tiled.
        let floating_only = vec![tiled_focused.clone(), floating_unfocused.clone()];
        assert_eq!(
            pick_window_at(&floating_only, &monitors, -900, 200)
                .unwrap()
                .address,
            "0xfloat"
        );

        // Two overlapping floats: the lower focusHistoryID (more recent) wins.
        let float_a = Window {
            floating: true,
            focus_history_id: 3,
            ..client("0xfloata", "3", 1, (-1000, 100), (500, 500), 3)
        };
        let float_b = Window {
            floating: true,
            focus_history_id: 1,
            ..client("0xfloatb", "3", 1, (-1000, 100), (500, 500), 1)
        };
        assert_eq!(
            pick_window_at(&[float_a, float_b], &monitors, -900, 200)
                .unwrap()
                .address,
            "0xfloatb"
        );
    }

    #[test]
    fn pinned_window_is_visible_even_on_an_inactive_workspace() {
        let monitors = monitors();
        let pinned = Window {
            pinned: true,
            ..client("0xpin", "99", 0, (50, 50), (400, 300), 2)
        };
        assert_eq!(
            pick_window_at(&[pinned], &monitors, 100, 100)
                .unwrap()
                .address,
            "0xpin"
        );
    }

    #[test]
    fn window_geometry_is_clipped_to_monitor_and_even_sized() {
        let monitors = monitors();
        let mut window = client("0x1", "2", 0, (-50, 20), (501, 300), 0);
        assert_eq!(
            window_capture_geometry(&window, &monitors).unwrap(),
            Geometry::new(0, 20, 450, 300).unwrap()
        );

        window.at = (0, 0);
        window.size = (501, 301);
        assert_eq!(
            window_capture_geometry(&window, &monitors).unwrap(),
            Geometry::new(0, 0, 500, 300).unwrap()
        );

        window.monitor_id = 999;
        assert!(window_capture_geometry(&window, &monitors).is_err());
    }

    #[test]
    fn validates_session_environment() {
        let mut vars = std::collections::HashMap::new();
        vars.insert("HYPRLAND_INSTANCE_SIGNATURE", "_abc_123");
        vars.insert("WAYLAND_DISPLAY", "wayland-1");
        vars.insert("XDG_SESSION_TYPE", "wayland");
        let lookup = |key: &str| vars.get(key).map(OsString::from);
        assert!(check_session_vars(lookup).is_ok());

        vars.insert("XDG_SESSION_TYPE", "x11");
        let lookup = |key: &str| vars.get(key).map(OsString::from);
        let err = check_session_vars(lookup).unwrap_err().to_string();
        assert!(err.contains("native Wayland"));
    }

    #[test]
    fn rejects_missing_hyprland_or_wayland_variables() {
        let lookup = |key: &str| match key {
            "WAYLAND_DISPLAY" => Some(OsString::from("wayland-1")),
            _ => None,
        };
        let err = check_session_vars(lookup).unwrap_err().to_string();
        assert!(err.contains("Hyprland Wayland session"));

        let lookup = |key: &str| match key {
            "HYPRLAND_INSTANCE_SIGNATURE" => Some(OsString::from("_abc")),
            _ => None,
        };
        let err = check_session_vars(lookup).unwrap_err().to_string();
        assert!(err.contains("X11 and XWayland sessions are not supported"));
    }
}
