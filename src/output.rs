//! Output directory, timestamped filenames, collision handling and atomic
//! publication of finalized recordings.

use std::env;
use std::fs::{self, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::process;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::error::AppError;

/// Directory under `$HOME` where completed recordings are stored.
pub const OUTPUT_PARENT: &str = "Videos";
pub const OUTPUT_APP_DIR: &str = "play-video";
pub const MP4_EXTENSION: &str = "mp4";

/// Build the recording directory from a home directory without touching the
/// filesystem. Pure helper used by the real workflow and tests.
pub fn recording_directory_from_home(home: &Path) -> PathBuf {
    home.join(OUTPUT_PARENT).join(OUTPUT_APP_DIR)
}

/// Resolve `~/Videos/play-video` from `$HOME`.
pub fn recording_directory() -> Result<PathBuf, AppError> {
    let home = env::var_os("HOME")
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            AppError::failed(
                "HOME is not set, so the output directory (~/Videos/play-video) cannot be determined.",
            )
        })?;
    Ok(recording_directory_from_home(Path::new(&home)))
}

/// Create the output directory (and missing parents).
pub fn ensure_output_directory(directory: &Path) -> Result<(), AppError> {
    fs::create_dir_all(directory).map_err(|error| {
        AppError::failed(format!(
            "Could not create output directory '{}': {error}",
            directory.display()
        ))
    })
}

/// Filename for a timestamp and collision suffix.
///
/// Suffix 0 is `YYYY-MM-DD_HH-MM-SS.mp4`; collision suffixes are `_1`, `_2`,
/// and so on before the extension.
pub fn filename_for(timestamp: &str, suffix: u32) -> String {
    if suffix == 0 {
        format!("{timestamp}.{MP4_EXTENSION}")
    } else {
        format!("{timestamp}_{suffix}.{MP4_EXTENSION}")
    }
}

/// Candidate output path for a timestamp and suffix.
pub fn candidate_path(directory: &Path, timestamp: &str, suffix: u32) -> PathBuf {
    directory.join(filename_for(timestamp, suffix))
}

/// Return the first non-existing path for `timestamp`, appending a numeric
/// suffix when needed.
pub fn next_available_path(directory: &Path, timestamp: &str) -> PathBuf {
    let mut suffix = 0_u32;
    loop {
        let candidate = candidate_path(directory, timestamp, suffix);
        if !candidate.exists() {
            return candidate;
        }
        suffix = suffix.saturating_add(1);
    }
}

fn unix_nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0)
}

fn format_tm(tm: &libc::tm) -> String {
    format!(
        "{:04}-{:02}-{:02}_{:02}-{:02}-{:02}",
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday,
        tm.tm_hour,
        tm.tm_min,
        tm.tm_sec
    )
}

/// Current local wall-clock time formatted as `YYYY-MM-DD_HH-MM-SS`.
pub fn current_local_timestamp() -> Result<String, AppError> {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| {
            AppError::failed(format!("System clock is before the Unix epoch: {error}"))
        })?
        .as_secs();
    let time = libc::time_t::try_from(seconds)
        .map_err(|_| AppError::failed("System clock is outside the supported range"))?;

    // SAFETY: `tm` is valid writable memory and `localtime_r` writes the
    // broken-down local time into it. The returned pointer either equals
    // `&tm` or is null; no pointers are retained.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let result = unsafe { libc::localtime_r(&time, &mut tm) };
    if result.is_null() {
        return Err(AppError::failed(
            "Could not determine the local time for the recording filename.",
        ));
    }
    Ok(format_tm(&tm))
}

/// A hidden temporary output file inside the destination directory.
///
/// wf-recorder writes to this file. It is never exposed under the final
/// timestamped name until the recorder has finalized it and validation has
/// passed. Dropping the guard without disarming removes any partial file.
#[derive(Debug)]
pub struct TempRecording {
    path: PathBuf,
    armed: bool,
}

impl TempRecording {
    /// Pick a unique hidden `.mp4` path in `directory`. The file itself is not
    /// created until wf-recorder opens it.
    pub fn new(directory: &Path) -> Result<Self, AppError> {
        let pid = process::id();
        for _ in 0..128 {
            let path = directory.join(format!(".play-video-{pid}-{}.mp4", unix_nanos()));
            if !path.exists() {
                return Ok(Self { path, armed: true });
            }
        }
        Err(AppError::failed(format!(
            "Could not allocate a temporary recording name in '{}'.",
            directory.display()
        )))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Prevent the guard from deleting the file; call after successful
    /// publication.
    pub fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for TempRecording {
    fn drop(&mut self) {
        if self.armed {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// A temporary wf-recorder log file which is removed on drop.
#[derive(Debug)]
pub struct TempLog {
    path: PathBuf,
}

impl TempLog {
    /// Create a unique log file and return the guard plus the open handle that
    /// should be passed as the recorder's stderr.
    pub fn create() -> Result<(Self, fs::File), AppError> {
        let pid = process::id();
        let directory = env::temp_dir();
        for _ in 0..128 {
            let path = directory.join(format!(".play-video-{pid}-{}.log", unix_nanos()));
            match OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(file) => return Ok((Self { path }, file)),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => {
                    return Err(AppError::failed(format!(
                        "Could not create a temporary log file in '{}': {error}",
                        directory.display()
                    )))
                }
            }
        }
        Err(AppError::failed(
            "Could not allocate a unique temporary log file name.",
        ))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempLog {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

/// Atomically publish a finalized temporary recording under a collision-free
/// timestamped name.
///
/// A hard link fails atomically with `AlreadyExists`, which makes suffix
/// selection race-free without overwriting another recording. Both files live
/// in the same directory, so hard linking stays on one filesystem. The
/// temporary name is removed only after the link succeeds.
pub fn publish_recording(
    temporary: &Path,
    directory: &Path,
    timestamp: &str,
) -> Result<PathBuf, AppError> {
    let mut suffix = 0_u32;
    loop {
        let candidate = candidate_path(directory, timestamp, suffix);
        match fs::hard_link(temporary, &candidate) {
            Ok(()) => {
                if let Err(error) = fs::remove_file(temporary) {
                    let _ = fs::remove_file(&candidate);
                    return Err(AppError::failed(format!(
                        "Could not remove temporary recording '{}': {error}",
                        temporary.display()
                    )));
                }
                return Ok(candidate);
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                suffix = suffix.checked_add(1).ok_or_else(|| {
                    AppError::failed("Could not find an unused numeric filename suffix.")
                })?;
            }
            Err(error) => {
                return Err(AppError::failed(format!(
                    "Could not save the recording as '{}': {error}",
                    candidate.display()
                )))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TestDir {
        path: PathBuf,
    }

    impl TestDir {
        fn new(tag: &str) -> Self {
            let path = env::temp_dir().join(format!(
                "play-video-output-test-{tag}-{}-{}-{}",
                process::id(),
                unix_nanos(),
                TEST_COUNTER.fetch_add(1, Ordering::SeqCst)
            ));
            fs::create_dir_all(&path).unwrap();
            Self { path }
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    #[test]
    fn builds_output_directory_from_home() {
        let home = Path::new("/home/alice");
        assert_eq!(
            recording_directory_from_home(home),
            PathBuf::from("/home/alice/Videos/play-video")
        );
    }

    #[test]
    fn formats_timestamped_names_and_numeric_suffixes() {
        assert_eq!(
            filename_for("2026-12-30_14-30-00", 0),
            "2026-12-30_14-30-00.mp4"
        );
        assert_eq!(
            filename_for("2026-12-30_14-30-00", 1),
            "2026-12-30_14-30-00_1.mp4"
        );
        assert_eq!(
            filename_for("2026-12-30_14-30-00", 12),
            "2026-12-30_14-30-00_12.mp4"
        );
    }

    #[test]
    fn local_timestamp_has_expected_shape() {
        let stamp = current_local_timestamp().unwrap();
        assert_eq!(stamp.len(), 19, "unexpected timestamp: {stamp}");
        let bytes = stamp.as_bytes();
        for (index, byte) in bytes.iter().enumerate() {
            match index {
                4 | 7 => assert_eq!(*byte, b'-'),
                10 => assert_eq!(*byte, b'_'),
                13 | 16 => assert_eq!(*byte, b'-'),
                _ => assert!(byte.is_ascii_digit(), "unexpected timestamp: {stamp}"),
            }
        }
    }

    #[test]
    fn next_available_path_skips_existing_suffixes() {
        let dir = TestDir::new("collisions");
        let stamp = "2026-12-30_14-30-00";
        assert_eq!(
            next_available_path(&dir.path, stamp),
            dir.path.join("2026-12-30_14-30-00.mp4")
        );

        fs::write(dir.path.join("2026-12-30_14-30-00.mp4"), b"first").unwrap();
        assert_eq!(
            next_available_path(&dir.path, stamp),
            dir.path.join("2026-12-30_14-30-00_1.mp4")
        );

        fs::write(dir.path.join("2026-12-30_14-30-00_1.mp4"), b"second").unwrap();
        fs::write(dir.path.join("2026-12-30_14-30-00_2.mp4"), b"third").unwrap();
        assert_eq!(
            next_available_path(&dir.path, stamp),
            dir.path.join("2026-12-30_14-30-00_3.mp4")
        );
    }

    #[test]
    fn publishing_never_overwrites_and_removes_the_temporary_file() {
        let dir = TestDir::new("publish");
        let stamp = "2026-12-30_14-30-00";
        let existing = dir.path.join("2026-12-30_14-30-00.mp4");
        fs::write(&existing, b"existing recording").unwrap();

        let temp_one = dir.path.join(".tmp-one.mp4");
        fs::write(&temp_one, b"new recording one").unwrap();
        let published_one = publish_recording(&temp_one, &dir.path, stamp).unwrap();
        assert_eq!(published_one, dir.path.join("2026-12-30_14-30-00_1.mp4"));
        assert_eq!(fs::read(&published_one).unwrap(), b"new recording one");
        assert_eq!(fs::read(&existing).unwrap(), b"existing recording");
        assert!(!temp_one.exists());

        let temp_two = dir.path.join(".tmp-two.mp4");
        fs::write(&temp_two, b"new recording two").unwrap();
        let published_two = publish_recording(&temp_two, &dir.path, stamp).unwrap();
        assert_eq!(published_two, dir.path.join("2026-12-30_14-30-00_2.mp4"));
        assert_eq!(fs::read(&published_two).unwrap(), b"new recording two");
        assert!(!temp_two.exists());
    }

    #[test]
    fn temp_recording_guard_cleans_up_unless_disarmed() {
        let dir = TestDir::new("guard");
        let stamp = "2026-12-30_14-30-00";

        // Simulate a successful publication.
        let mut temp = TempRecording::new(&dir.path).unwrap();
        assert!(temp.path().starts_with(&dir.path));
        assert!(temp
            .path()
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with(".play-video-"));
        fs::write(temp.path(), b"data").unwrap();
        let published = publish_recording(temp.path(), &dir.path, stamp).unwrap();
        temp.disarm();
        assert!(published.exists());

        // Simulate a failed/cancelled recording: partial file disappears.
        let failed = TempRecording::new(&dir.path).unwrap();
        fs::write(failed.path(), b"partial").unwrap();
        let failed_path = failed.path().to_path_buf();
        drop(failed);
        assert!(!failed_path.exists());
    }

    #[test]
    fn ensure_output_directory_creates_nested_paths() {
        let dir = TestDir::new("mkdir");
        let nested = dir.path.join("Videos").join("play-video");
        assert!(!nested.exists());
        ensure_output_directory(&nested).unwrap();
        assert!(nested.is_dir());
    }
}
