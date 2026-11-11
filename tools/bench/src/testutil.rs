//! Helpers for the unit tests. The integration tests have their own copy in
//! `tests/common`, they can't see this crate's test-only items.

use std::{
    fs, io::ErrorKind, os::unix::fs::PermissionsExt, path::Path, process::Command, thread,
    time::Duration,
};

/// Writes `body` as an executable `sh` script at `path`.
///
/// Running a file that was just written can fail with "text file busy"
/// when the tests run as threads of one process: another thread forks while
/// our write handle is open, and until that child execs it holds a copy of
/// the handle. Once any exec of the file succeeds no copy is left, so run it
/// once here, retrying while it is busy. The script exits right away when
/// `FAKE_WARM` is set.
pub(crate) fn write_executable(path: &Path, body: &str) {
    fs::write(
        path,
        format!("#!/bin/sh\n[ -n \"$FAKE_WARM\" ] && exit 0\n{body}\n"),
    )
    .expect("write script");
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).expect("chmod");

    for _ in 0..400 {
        match Command::new(path).env("FAKE_WARM", "1").status() {
            Err(err) if err.kind() == ErrorKind::ExecutableFileBusy => {
                thread::sleep(Duration::from_millis(5));
            }
            Ok(_) | Err(_) => return,
        }
    }
    panic!("{} stayed busy for 2 seconds", path.display());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripts_run_and_the_warmup_has_no_side_effects() {
        let dir = tempfile::tempdir().expect("tempdir");
        let marker = dir.path().join("ran");
        let script = dir.path().join("tool");
        write_executable(&script, &format!("touch '{}'", marker.display()));
        assert!(!marker.exists(), "the warmup must not run the body");

        let status = Command::new(&script).status().expect("runs");
        assert!(status.success());
        assert!(marker.exists());
    }
}
