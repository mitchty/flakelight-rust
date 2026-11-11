//! Finding the cargo workspace the benchmarks belong to.

use std::path::{Path, PathBuf};

use crate::{cmd, error::Error, tools::Tools};

/// A cargo workspace, which can be a subdirectory of the git checkout in a
/// monorepo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Workspace {
    /// Absolute directory containing the workspace `Cargo.toml`.
    pub root: PathBuf,
}

impl Workspace {
    /// A workspace rooted at `root`, as is.
    #[must_use]
    pub fn at(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// The workspace containing the current directory, per
    /// `cargo locate-project --workspace`.
    ///
    /// # Errors
    ///
    /// [`Error::NotInWorkspace`] if cargo gives back nothing usable, otherwise
    /// whatever running cargo or resolving its answer fails with.
    pub fn locate(tools: &Tools) -> Result<Self, Error> {
        let manifest = cmd::capture(
            &tools.cargo,
            &["locate-project", "--workspace", "--message-format", "plain"],
            None,
        )?;
        let dir = Path::new(&manifest)
            .parent()
            .filter(|dir| !dir.as_os_str().is_empty())
            .ok_or_else(|| Error::NotInWorkspace(manifest.clone()))?;
        let root = dir.canonicalize().map_err(|source| Error::Io {
            path: dir.to_owned(),
            source,
        })?;
        Ok(Self { root })
    }

    /// Where cargo puts build output for this workspace, honoring
    /// `CARGO_TARGET_DIR` and cargo config the same way cargo does.
    ///
    /// # Errors
    ///
    /// If cargo fails or prints something other than `cargo metadata` json.
    pub fn target_dir(&self, tools: &Tools) -> Result<PathBuf, Error> {
        let json = cmd::capture(
            &tools.cargo,
            &["metadata", "--format-version", "1", "--no-deps"],
            Some(&self.root),
        )?;
        parse_target_directory(&json)
    }

    /// `path` made absolute against the workspace, absolute paths are kept.
    ///
    /// ```
    /// use std::path::Path;
    /// use flakelight_rust_bench::workspace::Workspace;
    ///
    /// let ws = Workspace::at("/work/proj");
    /// assert_eq!(ws.resolve(Path::new("bench-results")), Path::new("/work/proj/bench-results"));
    /// assert_eq!(ws.resolve(Path::new("/elsewhere")), Path::new("/elsewhere"));
    /// ```
    #[must_use]
    pub fn resolve(&self, path: &Path) -> PathBuf {
        self.root.join(path)
    }
}

/// `target_directory` out of `cargo metadata` json.
fn parse_target_directory(json: &str) -> Result<PathBuf, Error> {
    #[derive(serde::Deserialize)]
    struct Metadata {
        target_directory: PathBuf,
    }
    serde_json::from_str::<Metadata>(json)
        .map(|m| m.target_directory)
        .map_err(Error::CargoMetadata)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::write_executable;

    #[test]
    fn target_directory_is_read_from_metadata() {
        let json =
            r#"{"packages":[],"workspace_root":"/w","target_directory":"/w/target","version":1}"#;
        assert_eq!(
            parse_target_directory(json).expect("valid"),
            Path::new("/w/target")
        );
    }

    #[test]
    fn metadata_without_a_target_directory_is_an_error() {
        assert!(matches!(
            parse_target_directory(r#"{"packages":[]}"#),
            Err(Error::CargoMetadata(_))
        ));
        assert!(matches!(
            parse_target_directory("not json"),
            Err(Error::CargoMetadata(_))
        ));
    }

    #[test]
    fn target_dir_asks_cargo_in_the_workspace() {
        let dir = tempfile::tempdir().expect("tempdir");
        let tools = fake_cargo(dir.path(), r#"{"target_directory":"/somewhere/target"}"#);
        let ws = Workspace::at(dir.path());
        assert_eq!(
            ws.target_dir(&tools).expect("answer"),
            Path::new("/somewhere/target")
        );
    }

    /// A fake `cargo` that answers `locate-project` with `answer`.
    fn fake_cargo(dir: &Path, answer: &str) -> Tools {
        let script = dir.join("cargo");
        write_executable(&script, &format!("printf '%s\\n' '{answer}'"));
        Tools {
            cargo: script.into_os_string(),
            ..Tools::default()
        }
    }

    #[test]
    fn locates_the_manifest_directory() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().canonicalize().expect("canonical");
        let tools = fake_cargo(&root, &root.join("Cargo.toml").display().to_string());
        assert_eq!(Workspace::locate(&tools).expect("located").root, root);
    }

    #[test]
    fn a_manifest_with_no_directory_is_not_a_workspace() {
        let dir = tempfile::tempdir().expect("tempdir");
        let tools = fake_cargo(dir.path(), "Cargo.toml");
        assert!(matches!(
            Workspace::locate(&tools),
            Err(Error::NotInWorkspace(_))
        ));
    }

    #[test]
    fn cargo_failing_is_an_error() {
        let dir = tempfile::tempdir().expect("tempdir");
        let script = dir.path().join("cargo");
        write_executable(&script, "exit 1");
        let tools = Tools {
            cargo: script.into_os_string(),
            ..Tools::default()
        };
        assert!(matches!(
            Workspace::locate(&tools),
            Err(Error::CommandFailed { .. })
        ));
    }

    #[test]
    fn resolve_keeps_absolute_paths() {
        let ws = Workspace::at("/a");
        assert_eq!(ws.resolve(Path::new("r")), Path::new("/a/r"));
        assert_eq!(ws.resolve(Path::new("/b")), Path::new("/b"));
    }
}
