//! Profiling a benchmark with samply or a flamegraph.
//!
//! The benchmarks are built with debuginfo into their own `profiling` target
//! directory so the normal bench profile cache isn't thrown away, then the
//! bench executable is run directly under the profiler. criterion's
//! `--profile-time` skips its analysis so only the benchmark itself is
//! sampled.

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use serde::Deserialize;

use crate::{cmd, config::Config, error::Error, tools::Tools, workspace::Workspace};

/// What to profile and how.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileOptions {
    /// The bench target to profile, needed when the crate has more than one.
    pub target: Option<String>,
    /// Write a flamegraph svg with `flamegraph` instead of opening samply.
    pub flamegraph: bool,
    /// Seconds criterion should run the benchmark for.
    pub profile_time: u32,
    /// Extra args for the bench executable, usually a benchmark name filter.
    pub extra_args: Vec<String>,
}

impl Default for ProfileOptions {
    fn default() -> Self {
        Self {
            target: None,
            flamegraph: false,
            profile_time: 10,
            extra_args: Vec::new(),
        }
    }
}

/// What was profiled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profiled {
    /// The bench executable that was run under the profiler.
    pub executable: PathBuf,
    /// The flamegraph svg if one was asked for.
    pub flamegraph: Option<PathBuf>,
}

/// A bench executable cargo built.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Executable {
    /// The bench target name.
    pub name: String,
    /// Where the executable is.
    pub path: PathBuf,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "reason")]
enum Message {
    #[serde(rename = "compiler-artifact")]
    Artifact(Artifact),
    #[serde(other)]
    Other,
}

#[derive(Debug, Deserialize)]
struct Artifact {
    executable: Option<PathBuf>,
    target: ArtifactTarget,
}

#[derive(Debug, Deserialize)]
struct ArtifactTarget {
    name: String,
    kind: Vec<String>,
}

/// The bench executables in `cargo build --message-format=json` output,
/// optionally only the one for the bench target `target`. Test executables of
/// libraries and binaries are not benches and are skipped.
///
/// # Errors
///
/// [`Error::CargoJson`] with the line number for output that isn't json.
///
/// ```
/// use flakelight_rust_bench::profile::bench_executables;
///
/// let out = r#"{"reason":"compiler-artifact","executable":"/t/add-1","target":{"name":"add","kind":["bench"]}}"#;
/// let found = bench_executables(out, None).unwrap();
/// assert_eq!(found[0].name, "add");
/// ```
pub fn bench_executables(output: &str, target: Option<&str>) -> Result<Vec<Executable>, Error> {
    let mut found: Vec<Executable> = Vec::new();
    for (index, line) in output.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let message: Message = serde_json::from_str(line).map_err(|source| Error::CargoJson {
            line: index + 1,
            source,
        })?;
        let Message::Artifact(Artifact {
            executable: Some(path),
            target: artifact,
        }) = message
        else {
            continue;
        };

        let is_bench = artifact.kind.iter().any(|kind| kind == "bench");
        let wanted = target.is_none_or(|target| target == artifact.name);
        let seen = found.iter().any(|known| known.path == path);
        if is_bench && wanted && !seen {
            found.push(Executable {
                name: artifact.name,
                path,
            });
        }
    }
    Ok(found)
}

/// The one executable to profile.
///
/// # Errors
///
/// [`Error::NoBenchExecutable`] for none, [`Error::AmbiguousBench`] for more
/// than one.
pub fn pick(mut executables: Vec<Executable>, target: Option<&str>) -> Result<Executable, Error> {
    match executables.len() {
        0 => Err(Error::NoBenchExecutable {
            target: target.map(str::to_owned),
        }),
        1 => executables.pop().ok_or(Error::NoBenchExecutable {
            target: target.map(str::to_owned),
        }),
        _ => Err(Error::AmbiguousBench(
            executables
                .iter()
                .map(|exe| exe.name.as_str())
                .collect::<Vec<_>>()
                .join(", "),
        )),
    }
}

/// A profiler invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// The profiler program.
    pub program: OsString,
    /// Its arguments, the bench executable and what it runs with included.
    pub args: Vec<OsString>,
}

/// How to run `executable` under a profiler: samply, or `flamegraph` writing
/// `svg` if that is given.
#[must_use]
pub fn plan(tools: &Tools, executable: &Path, svg: Option<&Path>, opts: &ProfileOptions) -> Plan {
    let bench_args = [
        "--bench".into(),
        "--profile-time".into(),
        opts.profile_time.to_string().into(),
    ]
    .into_iter()
    .chain(opts.extra_args.iter().map(OsString::from));

    let (program, leading): (&OsString, Vec<OsString>) = match svg {
        Some(svg) => (
            &tools.flamegraph,
            vec!["-o".into(), svg.into(), "--".into()],
        ),
        None => (&tools.samply, vec!["record".into()]),
    };
    Plan {
        program: program.clone(),
        args: leading
            .into_iter()
            .chain(std::iter::once(executable.into()))
            .chain(bench_args)
            .collect(),
    }
}

/// Builds the benchmarks of `cfg` with debuginfo and profiles one of them.
///
/// The build goes into `<cargo target dir>/profiling`. Debuginfo comes from
/// `CARGO_PROFILE_BENCH_DEBUG`, `true` unless you set it yourself.
///
/// # Errors
///
/// If building fails or finds no unambiguous bench executable, or the profiler
/// can't run or fails.
pub fn run(
    cfg: &Config,
    ws: &Workspace,
    tools: &Tools,
    opts: &ProfileOptions,
) -> Result<Profiled, Error> {
    let profiling_dir = ws.target_dir(tools)?.join("profiling");

    let mut build = Command::new(&tools.cargo);
    build
        .arg("bench")
        .args(cfg.cargo_args.split_whitespace())
        .args(["--no-run", "--message-format=json"])
        .current_dir(&ws.root)
        .env("CARGO_TARGET_DIR", &profiling_dir)
        .stderr(Stdio::inherit())
        .stdout(Stdio::piped());
    if std::env::var_os("CARGO_PROFILE_BENCH_DEBUG").is_none() {
        build.env("CARGO_PROFILE_BENCH_DEBUG", "true");
    }
    let described = cmd::describe(&tools.cargo, &build.get_args().collect::<Vec<_>>());
    let built = build.output().map_err(|source| Error::Spawn {
        command: described.clone(),
        source,
    })?;
    if !built.status.success() {
        return Err(Error::CommandFailed {
            command: described,
            status: built.status,
        });
    }

    let executable = pick(
        bench_executables(
            &String::from_utf8_lossy(&built.stdout),
            opts.target.as_deref(),
        )?,
        opts.target.as_deref(),
    )?;

    let svg = opts
        .flamegraph
        .then(|| profiling_dir.join(format!("{}-flamegraph.svg", cfg.name)));
    let plan = plan(tools, &executable.path, svg.as_deref(), opts);
    if let Some(svg) = &svg {
        eprintln!("writing {}", svg.display());
    }

    let described = cmd::describe(&plan.program, &plan.args);
    let status = Command::new(&plan.program)
        .args(&plan.args)
        .current_dir(&ws.root)
        .status()
        .map_err(|source| Error::Spawn {
            command: described.clone(),
            source,
        })?;
    if !status.success() {
        return Err(Error::CommandFailed {
            command: described,
            status,
        });
    }
    Ok(Profiled {
        executable: executable.path,
        flamegraph: svg,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn artifact(name: &str, kind: &str, executable: Option<&str>) -> String {
        let exe = executable.map_or_else(|| "null".to_owned(), |e| format!("\"{e}\""));
        format!(
            r#"{{"reason":"compiler-artifact","package_id":"x","executable":{exe},"target":{{"name":"{name}","kind":["{kind}"]}}}}"#
        )
    }

    fn output(lines: &[String]) -> String {
        lines.join("\n")
    }

    #[test]
    fn finds_bench_executables_only() {
        let out = output(&[
            artifact("demo", "lib", Some("/t/demo-lib-test")),
            artifact("demo", "bin", Some("/t/demo-bin-test")),
            artifact("add", "bench", Some("/t/add-1")),
            artifact("dep", "lib", None),
            r#"{"reason":"build-finished","success":true}"#.to_owned(),
        ]);
        let found = bench_executables(&out, None).expect("valid");
        assert_eq!(
            found,
            [Executable {
                name: "add".into(),
                path: "/t/add-1".into()
            }]
        );
    }

    #[test]
    fn a_target_filter_picks_by_name() {
        let out = output(&[
            artifact("add", "bench", Some("/t/add-1")),
            artifact("mul", "bench", Some("/t/mul-1")),
        ]);
        let names = |target| -> Vec<String> {
            bench_executables(&out, target)
                .expect("valid")
                .into_iter()
                .map(|e| e.name)
                .collect()
        };
        assert_eq!(names(None), ["add", "mul"]);
        assert_eq!(names(Some("mul")), ["mul"]);
        assert!(names(Some("nope")).is_empty());
    }

    #[test]
    fn the_same_executable_twice_is_one() {
        let line = artifact("add", "bench", Some("/t/add-1"));
        let found = bench_executables(&output(&[line.clone(), line]), None).expect("valid");
        assert_eq!(found.len(), 1);
    }

    #[test]
    fn unrelated_messages_and_blank_lines_are_ignored() {
        let out = "\n{\"reason\":\"compiler-message\",\"message\":{}}\n\n";
        assert!(bench_executables(out, None).expect("valid").is_empty());
    }

    #[test]
    fn garbage_reports_its_line() {
        let out = format!("{}\nnot json", artifact("add", "bench", Some("/t/a")));
        assert!(matches!(
            bench_executables(&out, None),
            Err(Error::CargoJson { line: 2, .. })
        ));
    }

    fn exe(name: &str) -> Executable {
        Executable {
            name: name.into(),
            path: format!("/t/{name}").into(),
        }
    }

    #[test]
    fn pick_wants_exactly_one() {
        assert_eq!(pick(vec![exe("add")], None).expect("one"), exe("add"));
        assert!(matches!(
            pick(vec![], None),
            Err(Error::NoBenchExecutable { target: None })
        ));
        assert!(matches!(
            pick(vec![], Some("x")),
            Err(Error::NoBenchExecutable { target: Some(_) })
        ));
        let Err(Error::AmbiguousBench(names)) = pick(vec![exe("add"), exe("mul")], None) else {
            panic!("two executables are ambiguous");
        };
        assert_eq!(names, "add, mul");
    }

    #[test]
    fn missing_target_message_names_it() {
        let err = Error::NoBenchExecutable {
            target: Some("mul".into()),
        };
        assert_eq!(err.to_string(), "no bench executable found named mul");
        let any = Error::NoBenchExecutable { target: None };
        assert_eq!(any.to_string(), "no bench executable found");
    }

    #[test]
    fn samply_plan() {
        let opts = ProfileOptions {
            extra_args: vec!["add".into()],
            ..ProfileOptions::default()
        };
        let plan = plan(&Tools::default(), Path::new("/t/add-1"), None, &opts);
        assert_eq!(plan.program, "samply");
        assert_eq!(
            plan.args,
            [
                "record",
                "/t/add-1",
                "--bench",
                "--profile-time",
                "10",
                "add"
            ]
        );
    }

    #[test]
    fn flamegraph_plan() {
        let opts = ProfileOptions {
            flamegraph: true,
            profile_time: 3,
            ..ProfileOptions::default()
        };
        let plan = plan(
            &Tools::default(),
            Path::new("/t/add-1"),
            Some(Path::new("/t/demo-flamegraph.svg")),
            &opts,
        );
        assert_eq!(plan.program, "flamegraph");
        assert_eq!(
            plan.args,
            [
                "-o",
                "/t/demo-flamegraph.svg",
                "--",
                "/t/add-1",
                "--bench",
                "--profile-time",
                "3"
            ]
        );
    }
}
