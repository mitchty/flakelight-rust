//! Tiny helpers for running programs and capturing what they print.

use std::{
    ffi::OsStr,
    path::Path,
    process::{Command, Stdio},
};

use crate::error::Error;

/// Human readable command line for error messages.
pub(crate) fn describe<S: AsRef<OsStr>>(program: &OsStr, args: &[S]) -> String {
    std::iter::once(program.to_string_lossy())
        .chain(args.iter().map(|a| a.as_ref().to_string_lossy()))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Runs `program` and returns its stdout with trailing whitespace removed.
/// stderr is passed through to ours.
///
/// # Errors
///
/// [`Error::Spawn`] if it can't start, [`Error::CommandFailed`] if it exits
/// non zero.
pub(crate) fn capture<S: AsRef<OsStr>>(
    program: &OsStr,
    args: &[S],
    cwd: Option<&Path>,
) -> Result<String, Error> {
    let mut command = Command::new(program);
    command.args(args).stderr(Stdio::inherit());
    if let Some(cwd) = cwd {
        command.current_dir(cwd);
    }

    let output = command.output().map_err(|source| Error::Spawn {
        command: describe(program, args),
        source,
    })?;
    if !output.status.success() {
        return Err(Error::CommandFailed {
            command: describe(program, args),
            status: output.status,
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout)
        .trim_end()
        .to_owned())
}

/// Like [`capture`] but quiet, for things that are nice to have like the cpu
/// model. `None` on any failure or empty output.
pub(crate) fn capture_quiet<S: AsRef<OsStr>>(
    program: impl AsRef<OsStr>,
    args: &[S],
) -> Option<String> {
    let output = Command::new(program)
        .args(args)
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    (output.status.success() && !text.is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn describe_joins_program_and_args() {
        assert_eq!(
            describe(OsStr::new("git"), &["status", "-s"]),
            "git status -s"
        );
    }

    #[test]
    fn capture_trims_trailing_newline() {
        let out = capture(OsStr::new("sh"), &["-c", "printf 'hi\\n\\n'"], None);
        assert_eq!(out.ok().as_deref(), Some("hi"));
    }

    #[test]
    fn capture_reports_failure() {
        let err = capture(OsStr::new("sh"), &["-c", "exit 3"], None);
        assert!(matches!(err, Err(Error::CommandFailed { .. })));
    }

    #[test]
    fn capture_reports_missing_program() {
        let err = capture::<&str>(OsStr::new("definitely-not-a-program-xyz"), &[], None);
        assert!(matches!(err, Err(Error::Spawn { .. })));
    }

    #[test]
    fn capture_quiet_swallows_failure_and_empty() {
        assert_eq!(capture_quiet("sh", &["-c", "exit 1"]), None);
        assert_eq!(capture_quiet("sh", &["-c", "printf ''"]), None);
        assert_eq!(
            capture_quiet("sh", &["-c", "printf ' x '"]).as_deref(),
            Some("x")
        );
    }
}
