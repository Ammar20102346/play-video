# play-video — detailed reference

> Quick overview and installation steps in Arabic: [README.md](../README.md).
> This file is the complete English reference covering architecture, detailed
> usage, troubleshooting and verification.

`play-video` is an interactive terminal screen recorder for **Hyprland on
Wayland** (Arch Linux). Despite its historical name, the command **records**
video; it does not play video. It captures a region, a full monitor, or a
clicked window; optionally records system audio, microphone audio, or both
mixed together; and saves a finalized H.264/AAC MP4 under
`~/Videos/play-video/`.

The Rust program owns the terminal interface, validation, process
supervision, signal handling, temporary audio routing and cleanup. Actual
screen capture and encoding are delegated to reliable native tools:
`wf-recorder` (wlroots screencopy + FFmpeg encoders), `slurp` (Wayland
pointer selection), `hyprctl` (Hyprland IPC), and `pactl` (PipeWire's
PulseAudio-compatible control interface).

## Verified environment

Built and exercised on Arch Linux against:

| Component | Version / role |
|---|---|
| Hyprland (`hyprctl`) | 0.57.2, native Wayland session |
| `wf-recorder` | 0.6.0, captures video and muxes/encodes via FFmpeg |
| `slurp` | 1.5.0, region / monitor / point selection |
| FFmpeg / libx264 / AAC | 9.1 (Arch `ffmpeg`), linked by `wf-recorder` |
| PipeWire, `pipewire-pulse`, WirePlumber | 1.6.12 / 0.5.21 |
| `pactl` (`libpulse`) | 17.0 |
| Rust / Cargo | 1.101.0 (crate declares `rust-version = "1.74"`) |

No X11 or XWayland dependency is used. The application runs only in a native
Hyprland Wayland session.

## Features

- Numbered capture-mode menu: **Region**, **Full screen**, **Window**.
- Mouse selection through `slurp`; **Escape** cancels cleanly before anything
  is recorded or created.
- Two independent audio prompts, always asked in this order and with these
  defaults:
  - `Record system audio? [Y/n]` — Enter means **Yes**
  - `Record microphone audio? [y/N]` — Enter means **No**
- All four audio combinations, including a real synchronized mix of system
  monitor audio and microphone audio.
- H.264 (libx264) MP4 video at 30 fps, CRF 20, preset `veryfast`.
- AAC stereo 48 kHz audio whenever either audio source is enabled.
- Ctrl+C (and SIGTERM) gracefully finalizes the MP4, reaps child processes,
  removes temporary routing and publishes the file only after validation.
- Race-free filename collision handling (`_1`, `_2`, ...).
- Actionable preflight checks and Arch Linux `pacman` hints for missing tools.

## Requirements and installation (Arch Linux)

### Runtime system packages

```bash
sudo pacman -S --needed \
  hyprland wf-recorder slurp ffmpeg libpulse \
  pipewire pipewire-pulse wireplumber
```

What each part provides:

- `hyprland` — the Wayland compositor and `hyprctl` (`hyprctl -j monitors`,
  `hyprctl -j clients`).
- `wf-recorder` — captures output/region buffers via wlr-screencopy and
  encodes/muxes with FFmpeg libraries. It also captures the selected
  PulseAudio-compatible source.
- `slurp` — interactive pointer selection for regions, monitors and window
  click points.
- `ffmpeg` — provides the FFmpeg libraries, `libx264` H.264 encoder and AAC
  encoder used by `wf-recorder`. `play-video` does not invoke the `ffmpeg`
  executable directly.
- `libpulse` — provides `pactl`, used to query default devices and manage the
  temporary mix modules.
- `pipewire`, `pipewire-pulse`, `wireplumber` — audio server and its
  PulseAudio-compatible interface/control layer.

Verify the audio user services are running:

```bash
systemctl --user status pipewire pipewire-pulse wireplumber
pactl info
```

`play-video` checks the required executables `wf-recorder`, `slurp`, `hyprctl`
and `pactl` before starting. PipeWire reachability and at least one default
audio device are checked before recording whenever an audio question is
answered Yes. A video-only recording does not contact PipeWire.

### Build dependencies

`rust` on Arch includes `rustc` and `cargo`:

```bash
sudo pacman -S --needed rust
```

### Build, test and install

From the repository root:

```bash
cargo fmt --all -- --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test
cargo build --release --locked
```

Install with Cargo (binary goes to `~/.cargo/bin/play-video`):

```bash
cargo install --path . --locked
```

Or copy the release binary directly:

```bash
install -Dm755 target/release/play-video "$HOME/.local/bin/play-video"
```

System-wide installation:

```bash
sudo install -Dm755 target/release/play-video /usr/local/bin/play-video
```

### Making `play-video` available in PATH

Both `~/.local/bin` and `~/.cargo/bin` are commonly already on PATH. Check
with:

```bash
command -v play-video
play-video --version
```

If needed, add the directory containing the binary to PATH:

```bash
# bash (~/.bashrc) and zsh (~/.zshrc)
export PATH="$HOME/.local/bin:$PATH"
# or, for a cargo install:
export PATH="$HOME/.cargo/bin:$PATH"
```

```fish
# fish (~/.config/fish/config.fish)
fish_add_path ~/.local/bin
```

Open a new terminal (or re-source the file), then run `play-video` from a
terminal inside Hyprland.

## Command-line interface

```text
play-video              Start the interactive recording workflow
play-video --help       Show detailed help
play-video -h           Same as --help
play-video --version    Print "play-video 0.1.0"
play-video -V           Same as --version
```

Unknown options or positional arguments exit with status 2 and print a hint to
run `play-video --help`. Help and version work without a Hyprland session.

## Interactive usage

Typical transcript (user input is shown after the prompts):

```text
$ play-video
Select capture mode:
  1) Region
  2) Full screen
  3) Window
Choice [1-3]: 1
Drag to select a region. Press Esc to cancel.
Record system audio? [Y/n] 
Record microphone audio? [y/N] y
Recording... Press Ctrl+C to stop and save.
^C
Recording saved successfully: /home/alex/Videos/play-video/2026-12-30_14-30-00.mp4
```

### 1. Capture mode

The menu accepts `1`, `2` or `3`; invalid choices are explained and
re-prompted. Every mouse selection runs `slurp` in its own process group.

#### 1) Region

- Prints `Drag to select a region. Press Esc to cancel.`
- Runs `slurp -d`; drag a rectangle with the pointer. `-d` shows the live
  dimensions box.
- The result must lie completely inside **one** active monitor. Regions that
  cross monitor boundaries or fall outside the active layout are rejected with
  an explanation before audio questions or recording.
- Width and height are snapped down to even values (keeping the top-left
  corner), because H.264 4:2:0 encoding requires even dimensions. The minimum
  usable size is 2x2 logical pixels (a 3x3 drag becomes 2x2).
- Escape or a click-without-drag cancels `slurp` with status 1 and the message
  `selection cancelled`. `play-video` then prints
  `Selection cancelled. No recording was created.` and exits 0.

#### 2) Full screen

- With exactly one active monitor, it is selected automatically and a line
  such as `Using the only monitor: HDMI-A-1 (2560x1440).` is printed.
- With multiple active monitors, `slurp -o -r -f %o` overlays each output as a
  clickable rectangle. Click the monitor to record; Escape cancels.
- Capture uses `wf-recorder -o <monitor-name>`, so the whole output is
  recorded directly rather than an approximated geometry string.
- Monitor modes with zero or odd pixel dimensions are rejected before
  recording.

#### 3) Window

- Prints `Click the window to record. Press Esc to cancel.`
- `slurp -p -f "%x,%y"` performs a single-pixel pointer click and returns the
  global logical click point.
- The program then queries fresh `hyprctl -j clients` and `hyprctl -j monitors`
  data and chooses the eligible visible window under that point:
  - only mapped, non-hidden, non-suspended windows on a monitor's active
    workspace, the currently shown special workspace, or pinned windows are
    considered;
  - stacking preference is: special workspace over fullscreen, fullscreen
    over pinned, pinned over floating, floating over tiled, then lowest
    `focusHistoryID` (most recently focused);
  - the window's `at`/`size` rectangle is clipped to its monitor and snapped to
    even dimensions, so the captured region is the window's **visible screen
    geometry**.
- Clicking a gap, bar, or area with no eligible window prints
  `No recordable window was found at (x, y)...` and lets you click again;
  Escape still cancels.
- Window capture is a fixed screen rectangle. Moving, resizing, minimizing or
  switching workspaces after recording starts does not change the captured
  region.

### 2. Audio questions

Both questions are always asked (the second is never skipped), in this exact
order:

```text
Record system audio? [Y/n] 
Record microphone audio? [y/N] 
```

- `[Y/n]` means **Yes is the default**: pressing Enter (or entering only
  whitespace) enables system audio.
- `[y/N]` means **No is the default**: pressing Enter disables microphone
  audio.
- Answers `y`, `yes`, `n` and `no` are accepted case-insensitively, with
  surrounding whitespace ignored. Anything else prints
  `Invalid answer '...'. Please enter y or n (or press Enter for the default).`
  and re-prompts the same question.
- **System audio** is the monitor source of the current default PipeWire
  output: `pactl get-default-sink` followed by appending `.monitor`.
- **Microphone audio** is the current default PipeWire input:
  `pactl get-default-source`.
- `play-video` never calls `set-default-sink`, `set-default-source`,
  `wpctl set-default`, or changes mute/volume state. Persistent defaults and
  PipeWire configuration are untouched.
- If the default microphone is currently muted, a warning is printed before
  recording. Recording still proceeds because a muted source is still a valid
  requested source; unmute it (for example in `pavucontrol`) beforehand if you
  want audible microphone input.

#### All four audio combinations

| System audio | Microphone audio | Capture source passed to `wf-recorder` | PipeWire objects created | Audio track |
|---|---|---|---|---|
| No | No | none | none | none — video only |
| Yes | No | `<default-sink>.monitor` | none | AAC stereo 48 kHz |
| No | Yes | `<default-source>` | none | AAC stereo 48 kHz |
| Yes | Yes | `play_video_mix_<pid>_<nonce>.monitor` | one temporary `module-null-sink` + two `module-loopback` instances | AAC stereo 48 kHz containing both sources mixed |

For the both-enabled case:

1. `pactl load-module module-null-sink sink_name=play_video_mix_... rate=48000 channels=2 ...`
   creates a 48 kHz stereo virtual sink with a monitor source.
2. Two `module-loopback` instances with `latency_msec=20`,
   `source_dont_move=true` and `sink_dont_move=true` route:
   - the default output's `.monitor` into the temporary sink, and
   - the default input source into the same temporary sink.
3. `wf-recorder` records the temporary sink's monitor and encodes it as one
   AAC track, so both sources are summed in the PipeWire graph and muxed with
   video by the same recorder.
4. On every exit path, module IDs returned by `pactl load-module` are unloaded
   in reverse order (loopbacks first, then the null sink). The recording is
   not published until audio cleanup succeeds. A failure while loading any
   module unloads all earlier modules and stops before video recording starts.

Single-source audio is captured directly from its real PipeWire source. If the
requested source, monitor, or mix configuration cannot be created, the program
fails with an actionable error before `wf-recorder` is started; it never
silently falls back to silent/video-only recording.

### 3. Recording and encoding defaults

After the recorder has stayed alive through a short startup probe, the
program prints exactly:

```text
Recording... Press Ctrl+C to stop and save.
```

`wf-recorder` diagnostics (FFmpeg/x264 logs) go to a private temporary log
instead of cluttering the terminal. That log is shown only when startup or
recording fails, and is deleted afterward.

| Setting | Default | Notes |
|---|---|---|
| Container | MP4 (`-m mp4`) | `mov,mp4,m4a,3gp,3g2,mj2` in ffprobe |
| Video codec | H.264 via `libx264` | Software encoding; no GPU-specific encoder required |
| Quality | CRF 20 | High visual quality |
| Preset | `veryfast` | Suitable for realtime software encoding; wf-recorder 0.6.0 adds its own low-latency x264 tuning |
| Frame rate | 30 fps constant | Output filter duplicates frames to produce CFR video |
| Pixel format | 8-bit 4:2:0 | Screen RGB is converted to full-range `yuvj420p` by FFmpeg |
| Audio codec | AAC-LC, stereo, 48 kHz | Applied whenever either audio source is enabled; wf-recorder's default 128 kb/s bitrate |
| Audio/video sync | Single muxer | wf-recorder muxes both streams; loopback latency is 20 ms per source |

Audio and video tracks in the produced files were checked with `ffprobe`:
AAC durations track the video duration to within a few milliseconds.

## Output files

- Directory: `~/Videos/play-video/` (`$HOME/Videos/play-video`), created
  automatically only after a valid target and audio configuration are ready.
- Filename: local wall-clock time at recording start:
  `YYYY-MM-DD_HH-MM-SS.mp4`, for example `2026-12-30_14-30-00.mp4`.
- Collision handling: if the name already exists, `_1`, `_2`, ... is inserted
  before `.mp4` (for example `2026-12-30_14-30-00_1.mp4`). Publication uses a
  hard link with atomic `AlreadyExists` detection, so an existing recording is
  never overwritten even if another process creates the same name
  concurrently.

During recording, `wf-recorder` writes a hidden temporary file such as
`.play-video-<pid>-<nonce>.mp4` in the destination directory. It is renamed
into its public name only after the recorder exits successfully, the file is
confirmed to exist as a regular non-empty file, and temporary audio routing
has been removed. Failed, cancelled or forced-terminated recordings leave no
partial public file and no hidden temporary file.

After a successful stop, the only output is:

```text
Recording saved successfully: /absolute/path/to/2026-12-30_14-30-00.mp4
```

(With a leading blank line when a terminal echoed `^C`.) The program does not
open a file manager, play the video, or send a desktop notification.

## Stopping, signals and cleanup

### Ctrl+C while recording

The program installs handlers for SIGINT (Ctrl+C), SIGTERM and SIGHUP that only
record the signal number in an atomic flag. `wf-recorder` and `slurp` run in
their own process groups, so terminal Ctrl+C is delivered to `play-video`
alone and is forwarded deliberately.

When Ctrl+C (or SIGTERM/SIGHUP) arrives while recording:

1. SIGINT is sent to the `wf-recorder` process group, allowing its own signal
   handler to flush encoders and write the MP4 `moov` atom.
2. `play-video` waits up to **15 seconds** for graceful exit. If the recorder
   is stuck, it escalates to SIGTERM (3 seconds) and then SIGKILL to the whole
   process group, reaping the child. A forced stop is treated as failure: the
   unfinished recording is removed and never reported as saved.
3. The temporary file is checked to exist, be a regular file and have
   non-zero size.
4. Any temporary PipeWire modules are unloaded and verified.
5. The file is atomically published under its timestamped (or `_N`) name.
6. The success message and absolute path are printed once.

A saved Ctrl+C/SIGTERM recording exits with status **0**.

### Other stop and failure paths

- **SIGINT/SIGTERM/SIGHUP before recording starts** (menu, audio prompt, or
  while `slurp` is active): `slurp`, if any, is terminated and reaped; no audio
  modules, output directory or files are created. Prints
  `Cancelled (received signal N); no recording was saved.` and exits
  `128 + signal` (for example 130 for SIGINT).
- **Escape/click cancel in `slurp`**: exit status 0 with
  `Selection cancelled. No recording was created.`
- **Unexpected `wf-recorder` exit** (crash, killed externally, encoder error):
  the child is reaped, temporary file/log and audio routing are removed, the
  last recorder diagnostics are printed, and the program exits 1. No public
  MP4 is created.
- **Recording startup failure**: detected during a 350 ms startup probe (or
  immediately afterward in the monitor loop), with the same cleanup and
  diagnostics.
- **Audio initialization failure**: occurs before `wf-recorder` is spawned.
  Partially loaded modules are unloaded by an RAII guard.
- **Missing dependency or session/preflight failure**: no files or processes
  are created.

Other exit codes: `1` for runtime failures, `2` for invalid command-line usage.
SIGKILL cannot be caught; see Troubleshooting for removing stale modules after
an uncatchable kill.

## Architecture and source layout

| File | Responsibility |
|---|---|
| `src/main.rs` | Entry point, CLI dispatch, exit codes, final success/error rendering |
| `src/cli.rs` | Argument parsing, `--help` text, `--version` |
| `src/workflow.rs` | End-to-end orchestration: preflight, selection, audio prompts, recording, validation, cleanup, publication |
| `src/input.rs` | `PromptIo` abstraction, real `TerminalIo` using interruptible `poll(2)` reads, menu and yes/no prompt logic |
| `src/selection.rs` | `slurp` process-group management, region/monitor/window selection, cancellation classification |
| `src/hyprland.rs` | `hyprctl -j` JSON parsing, monitor logical bounds, workspace visibility, window picking/stacking heuristic, geometry clipping |
| `src/geometry.rs` | Slurp geometry parsing, rectangle math, scale/rotation layout, region validation, even-dimension snapping |
| `src/audio.rs` | `pactl` queries, default-device validation, temporary null-sink/loopback mix route, RAII and explicit cleanup |
| `src/recorder.rs` | `wf-recorder` argument construction, startup probe, signal-driven graceful stop, forced-stop escalation, log tail diagnostics, child reaping on Drop |
| `src/output.rs` | `$HOME` output path, local timestamp, collision-safe names, hidden temp file/log guards, atomic hard-link publication |
| `src/deps.rs` | PATH executable lookup, aggregated missing-tool error with `pacman` command |
| `src/signals.rs` | Async-signal-safe SIGINT/SIGTERM/SIGHUP flag handling |
| `src/process_util.rs` | Process-group signalling, polled waits, force-termination helper |
| `src/error.rs` | `AppError::{Cancelled, Interrupted, Failed}` mapping to exit behavior |
| `tests/cli.rs` | Black-box tests for help/version/usage and preflight failures with clean environments |

Design notes:

- All child processes are launched with `std::process::Command` and explicit
  argument lists, never through a shell or interpolated command string.
- `process_group(0)` isolates helper children. All waits poll with short
  intervals and check the signal flag, so cleanup remains responsive.
- Terminal prompting is behind `PromptIo`; workflow input logic is unit-tested
  with a scripted in-memory implementation. Process/audio/recording code is
  separated from TTY I/O.
- No long-lived daemon, configuration file, systemd unit, or persistent
  PipeWire module is installed. Cargo dependencies are only `libc`, `serde`
  (derive) and `serde_json`.

## Troubleshooting

### PipeWire / PulseAudio-compatible service problems

Typical error:

```text
Error: Cannot reach the PipeWire PulseAudio-compatible server via pactl: ...
```

Check and start the user services:

```bash
systemctl --user status pipewire pipewire-pulse wireplumber
systemctl --user start pipewire pipewire-pulse wireplumber
pactl info
```

Make sure `pipewire-pulse` and `libpulse` are installed:

```bash
sudo pacman -S --needed pipewire pipewire-pulse wireplumber libpulse
```

If a previous run was killed with `SIGKILL` (which cannot be trapped) and left
a virtual mixer behind, inspect and remove it:

```bash
pactl list short modules | grep play_video_mix
pactl unload-module <module-id>
```

Normal exits, Ctrl+C, SIGTERM, SIGHUP, startup failures and startup errors all
clean these modules automatically.

### Default audio devices and silence

Inspect current defaults and server-side devices:

```bash
pactl get-default-sink
pactl get-default-source
wpctl status
```

Select an active default (this changes your default, so do it deliberately):

```bash
wpctl set-default <id>
# or
pactl set-default-sink <sink-name>
pactl set-default-source <source-name>
# or use pavucontrol
```

- System audio only works when the default sink exposes
  `<sink>.monitor` (normal for PipeWire/PulseAudio sinks).
- If the default microphone is muted, `play-video` prints a warning; audio
  recorded from it will be silent until you unmute it.
- When both sources are enabled, the program verifies both exist and that the
  temporary monitor source appears before starting the recorder. A failure
  here stops before video recording; read the printed `pactl` error and check
  `pactl list short sources` / `pactl list short modules`.
- Bluetooth or USB devices may have extra latency. Both loopbacks use 20 ms
  latency and are mixed into one graph; any device-specific delay reported by
  PipeWire still applies to that source.

### Missing tools

Preflight aggregates all missing commands, for example:

```text
Error: Missing required commands: wf-recorder (package: wf-recorder), slurp (package: slurp).
Install them on Arch Linux with:
  sudo pacman -S --needed slurp wf-recorder
```

Install all runtime packages at once:

```bash
sudo pacman -S --needed hyprland wf-recorder slurp ffmpeg libpulse pipewire pipewire-pulse wireplumber
```

### Hyprland/Wayland capture problems

1. Confirm you are in a native Hyprland session, not X11, a TTY outside the
   compositor, or another desktop:

   ```bash
   echo "$XDG_SESSION_TYPE" "$WAYLAND_DISPLAY" "$HYPRLAND_INSTANCE_SIGNATURE"
   hyprctl monitors
   ```

   `XDG_SESSION_TYPE` should be `wayland`; `WAYLAND_DISPLAY` and
   `HYPRLAND_INSTANCE_SIGNATURE` must be non-empty. Preflight also queries
   `hyprctl -j monitors` and requires at least one active monitor.

2. Check that capture works outside `play-video`:

   ```bash
   wf-recorder -L             # lists outputs as wf-recorder sees them
   wf-recorder -o HDMI-A-1 -f /tmp/test.mp4   # press Ctrl+C to stop
   slurp                      # drag; press Esc to cancel
   ```

3. Run `play-video` from a terminal inside Hyprland with access to the
   Wayland socket (`XDG_RUNTIME_DIR`, `WAYLAND_DISPLAY`). Nested or remote
   sessions without layer-shell/screencopy support, and non-wlroots
   compositors, are not supported.
4. X11/XWayland is not used by `play-video`. A window from an XWayland app can
   still be recorded as pixels if Hyprland reports it in `hyprctl clients`, but
   no X11 tooling is required or consulted.
5. If `wf-recorder` fails after launch, the error includes its last diagnostic
   lines. A region that cannot be found on a single output, an odd monitor
   mode, a missing encoder, or a display layout change usually appears there.
6. Ensure `~/Videos/play-video` is writable and on a filesystem that supports
   hard links (ext4, btrfs, xfs, tmpfs, and most Linux filesystems do). Output
   is written to a hidden temporary file in the same directory first.

## Capture limitations

- **Region:** must stay inside one active monitor; cross-monitor regions are
  intentionally rejected because `wf-recorder` must associate a region with a
  single output. Odd dimensions are trimmed by one logical pixel.
- **Window:** captures the window's static visible rectangle at selection
  time, not a live window stream. Moving, resizing, obscuring, minimizing, or
  changing workspace does not follow the window. Content outside the monitor
  is clipped. Layer-shell surfaces (bars, notifications, launchers) are not
  selectable as windows; clicking where only a layer surface exists behaves as
  a gap. Hyprland does not expose a raw z-order, so overlapping windows use
  the stacking heuristic described above; among overlapping floating windows
  with equal stacking class, focus history can differ from visual stacking in
  rare cases.
- **Full screen / multi-monitor:** monitors are captured individually by
  output name; there is no combined all-monitors canvas mode. A headless or
  mirrored output behaves as Hyprland exposes it.
- **Scale/rotation:** monitor bounds are computed from Hyprland's physical
  mode, transform, scale and position, matching logical xdg-output geometry.
  Fractional scaling can round the captured logical region; output dimensions
  are always even after trimming.
- **Frame rate/encoding:** fixed 30 fps software H.264 at CRF 20 with preset
  `veryfast`. High-resolution displays (1440p/4K) use significant CPU; there
  is no hardware-encoder or adjustable bitrate/fps flag in this version. HDR
  and 10-bit capture are not specially handled; output is 8-bit 4:2:0.
- **Audio:** only the current default output's monitor and current default
  input are available; per-application capture or selecting non-default
  devices is intentionally out of scope. Device defaults are snapshotted when
  audio is prepared. Changing defaults afterward does not retarget the
  temporary loopbacks.
- **Very short recordings:** stopping almost immediately can produce no usable
  frames; such a file is reported as a failure rather than published.
- **Uncatchable termination:** SIGKILL or a power loss during recording can
  leave a hidden `.play-video-*.mp4` temp file and/or temporary
  `play_video_mix_*` modules. Clean them manually as shown in Troubleshooting;
  completed recordings are only ever published after cleanup and validation.

## Verification performed

The following checks were run in the live Arch/Hyprland environment described
above (with `HOME` pointed at isolated temporary directories, and with
temporary virtual PipeWire devices/tones for audio-content checks; all
temporary devices, defaults, windows, fake outputs and modules were removed
afterward):

- `cargo fmt --all -- --check` — clean.
- `cargo clippy --all-targets --all-features -- -D warnings` — clean.
- `cargo test` — **64 tests passed** (58 unit tests + 6 binary integration
  tests), covering yes/no parsing, prompt defaults/re-prompts, geometry
  parsing/validation/even snapping, monitor transform/scale logic, window
  visibility/stacking/clipping, recorder argument construction, timestamp and
  collision naming, atomic collision-safe publication, temp guards, session
  environment checks, missing-tool aggregation and executable lookup.
- **Region:** dragged a real rectangle with pointer input; video-only output
  contained H.264 only, no audio stream. Region cancellation with Escape exited
  0, created no directory or file.
- **Full screen:** single monitor auto-selected and recorded at 2560x1440.
  With a temporary second Hyprland headless output (`HEADLESS-1`, 1920x1080 at
  x=2560), the multi-monitor hint and `slurp -o -r` overlay appeared; clicking
  the second monitor produced a 1920x1080 H.264 file. Escape in the
  multi-monitor overlay exited 0 with no output.
- **Window:** clicked a tiled `kitty` window whose Hyprland geometry was
  `72,12 1231x1416`; output was H.264 **1230x1416** (width trimmed from odd
  1231). Clicking the gap between tiles printed the retry message; the next
  click succeeded. Window selection cancel via Escape exited 0 with no files.
- **Audio combinations (content checked by decoding AAC to WAV and measuring
  tone amplitudes):**
  - neither: no audio stream;
  - system only: 440 Hz played into a virtual default output appeared at
    ~0.085 amplitude, with 880 Hz effectively absent; AAC 48 kHz stereo;
  - microphone only: 880 Hz played into a virtual default source created with
    `module-remap-source` appeared at ~0.088 amplitude, with 440 Hz absent; AAC
    48 kHz stereo; a muted real microphone produced the expected warning;
  - both: 440 Hz (system) and 880 Hz (mic) appeared together at ~0.083–0.090
    amplitude in early, middle and late one-second analysis windows — both
    sources were mixed continuously into the single AAC track. Temporary
    `play_video_mix_*` and `module-loopback` modules were gone after exit, and
    the original default sink/source were restored.
- **Stopping:** real terminal Ctrl+C (`0x03` through a PTY) saved a valid
  playable MP4, exited 0 and printed only the success line with the absolute
  path. SIGTERM during recording also finalized and saved. Ctrl+C at the menu
  prompt and audio prompt exited 130 within ~30 ms with no files. SIGINT while
  `slurp` was active removed the `slurp` process and exited 130.
- **Failures/cleanup:** externally SIGKILLing `wf-recorder` while both audio
  sources were enabled produced exit 1, diagnostics, no public or hidden
  output file, no leftover recorder process, and no leftover temporary
  modules. A fake `wf-recorder` exiting 1 produced a clear startup failure with
  its stderr diagnostics and no file. Pointing `PULSE_SERVER` at a dead socket
  with system audio requested failed before output-directory creation with
  actionable PipeWire instructions.
- **Missing dependencies:** integration tests run the binary with an empty
  PATH and confirm exit 1 with all four commands, package names and the
  `sudo pacman -S --needed ...` command. Binary tests also confirm refusal
  outside Hyprland/Wayland and with `XDG_SESSION_TYPE=x11`.
- **Filename collisions:** pre-created base and `_1` files for a range of
  timestamps; the recording was published as `..._2.mp4`, while pre-existing
  files remained byte-for-byte unchanged.
- **Invalid interactive input:** invalid menu and yes/no answers were
  re-prompted with clear messages; all valid answers were accepted.
- **Final state check:** no `wf-recorder` or `slurp` processes, no
  `play-video` temp logs, no test audio modules, no fake monitor, and original
  default sink/source verified restored.

## Manual test checklist

Use a terminal inside Hyprland. To avoid mixing test recordings with real
ones, optionally isolate output first:

```bash
export TEST_HOME="$(mktemp -d)"
HOME="$TEST_HOME" play-video
```

- [ ] **Build quality:** `cargo fmt --all -- --check`, `cargo clippy
      --all-targets --all-features -- -D warnings`, `cargo test` and
      `cargo build --release --locked` all succeed.
- [ ] **CLI basics:** `play-video --help` shows capture modes, audio defaults,
      encoding defaults, output path and install command; `play-video
      --version` prints `play-video 0.1.0`; `play-video --bogus` exits 2.
- [ ] **Region, video only:** choose `1`, drag a rectangle, answer `n` then
      `n`. Confirm `Recording...`, press Ctrl+C. Verify exit 0, one success
      line with absolute path, an H.264 MP4 with no audio stream, even
      dimensions, and a playable file (`ffprobe`/`mpv`).
- [ ] **Region cancel:** choose `1`, press Escape (and separately try a
      click without dragging). Confirm exit 0, `Selection cancelled. No
      recording was created.`, and no file or empty output file.
- [ ] **Audio prompt defaults:** choose `2`/`3` and press Enter at both audio
      questions. Confirm system audio is enabled and microphone is disabled
      (video has AAC from system source only).
- [ ] **Invalid input re-prompt:** enter `9`/text at the menu and `maybe` at
      audio prompts; confirm clear re-prompts and that valid input continues.
- [ ] **Case-insensitive answers:** try `YES`, `No`, `y`, `n`; all are accepted
      in either audio question.
- [ ] **Full screen, single monitor:** choose `2`, confirm automatic monitor
      message, record, Ctrl+C. Verify video dimensions match the monitor.
- [ ] **Full screen, multiple monitors:** with at least two active monitors
      (a temporary headless Hyprland output can be used), choose `2`; confirm
      the output-select overlay, click each monitor in turn and verify the
      recorded file matches that monitor's mode. Press Escape once and verify
      clean cancellation.
- [ ] **Window:** choose `3`, click a non-fullscreen window; verify the output
      dimensions equal that window's visible geometry (clipped to its monitor,
      odd dimensions trimmed). Click a gap/bar and verify the retry message;
      click a window again or press Escape to cancel.
- [ ] **Video-only combination:** system `n`, microphone `n`; verify no audio
      stream.
- [ ] **System-only combination:** system Enter/`y`, microphone Enter/`n`;
      play audible/visible test sound on the default output and verify the
      recorded AAC contains it.
- [ ] **Microphone-only combination:** system `n`, microphone `y`; ensure the
      default microphone is unmuted, speak or feed a test source, and verify
      the AAC contains only microphone audio.
- [ ] **Both sources mixed:** system `y`, microphone `y`; play/feed distinct
      audio into the default output and microphone (for example 440 Hz and
      880 Hz tones). Extract the AAC (`ffmpeg -i out.mp4 -vn tone.wav`), inspect
      the spectrum, and confirm **both** tones are present across the
      recording. Confirm the output has exactly one audio track and it is AAC.
- [ ] **Audio failure before recording:** choose system audio Yes, then run
      with `PULSE_SERVER=unix:/tmp/nonexistent-pulse play-video`; verify an
      actionable PipeWire error, exit 1, and no output file/directory.
- [ ] **Ctrl+C finalization:** while recording, press Ctrl+C; after the command
      returns, verify the reported path exists, is non-empty, plays from start
      to end, and has matching audio/video durations.
- [ ] **SIGTERM:** start a recording, send `kill -TERM <play-video-pid>` from
      another terminal; verify the recording is saved and exit is 0.
- [ ] **Unexpected recorder failure:** start recording, `kill -9` the child
      `wf-recorder`; verify exit 1, diagnostic text, no public/hidden output
      file, no leftover `wf-recorder`/`slurp`, and no `play_video_mix_*` or
      extra loopback modules.
- [ ] **Missing dependencies:** run
      `PATH=/nonexistent HYPRLAND_INSTANCE_SIGNATURE=x WAYLAND_DISPLAY=w
      XDG_SESSION_TYPE=wayland play-video`; verify all missing commands,
      packages and the `pacman -S --needed` command are shown, exit 1, no
      files. Separately run outside Hyprland and verify the session error.
- [ ] **Filename collision:** pre-create the expected `<timestamp>.mp4` and
      `<timestamp>_1.mp4` (unit tests cover this automatically); record again
      and verify `_2` is used and existing files are unchanged.
- [ ] **Cleanup after success:** `pgrep -ax wf-recorder`, `pgrep -ax slurp`,
      `find ~/Videos/play-video -name '.*' -type f`,
      `pactl list short modules | grep -E 'play_video_mix|module-loopback'`
      all show nothing unexpected. Confirm
      `pactl get-default-sink`/`get-default-source` are unchanged.
- [ ] **No persistent audio changes:** before/after a both-sources recording,
      compare default sink/source and verify no PipeWire/WirePlumber
      configuration files were modified.

## Uninstallation

No services, udev rules, or PipeWire configuration are installed.

```bash
# If installed with cargo:
cargo uninstall play-video

# If installed manually to ~/.local/bin:
rm -f "$HOME/.local/bin/play-video"

# If installed system-wide:
sudo rm -f /usr/local/bin/play-video

# Optional: remove this project's recordings (irreversible):
rm -rf "$HOME/Videos/play-video"
```

Remove the PATH line you added, if any, and delete the project directory.

## License

MIT — see [LICENSE](../LICENSE).
