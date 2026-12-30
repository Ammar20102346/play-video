//! `play-video` records a Hyprland/Wayland screen to an MP4 file.
//!
//! The binary name is historical: this application records video rather than
//! playing it. The crate is split into small modules so terminal prompts,
//! geometry validation, audio routing, process supervision and output file
//! management can be tested independently.

pub mod audio;
pub mod cli;
pub mod deps;
pub mod error;
pub mod geometry;
pub mod hyprland;
pub mod input;
pub mod output;
pub mod process_util;
pub mod recorder;
pub mod selection;
pub mod signals;
pub mod workflow;
