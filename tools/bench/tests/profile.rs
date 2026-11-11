//! End to end tests of `profile::run` against fake `cargo`, `samply` and
//! `flamegraph` programs that log how they were called.

mod common;

use std::{
    fs,
    path::{Path, PathBuf},
};

use common::{Env, config};
use flakelight_rust_bench::{
    error::Error,
    profile::{self, ProfileOptions},
};

/// A fake cargo that answers `metadata` with `<root>/target` and for
/// `bench --no-run` logs its args and environment then prints one compiler
/// artifact per `(name, kind)` in `artifacts`.
fn cargo(root: &Path, artifacts: &[(&str, &str)]) -> String {
    let lines: String = artifacts
        .iter()
        .map(|(name, kind)| {
            format!(
                r#"printf '%s\n' '{{"reason":"compiler-artifact","executable":"{root}/bin/{name}","target":{{"name":"{name}","kind":["{kind}"]}}}}'
"#,
                root = root.display()
            )
        })
        .collect();
    format!(
        r#"
case "$1" in
metadata) printf '{{"target_directory":"{root}/target"}}\n' ;;
bench)
  printf '%s|%s|%s|%s\n' "$*" "$PWD" "$CARGO_TARGET_DIR" "${{CARGO_PROFILE_BENCH_DEBUG:-unset}}" >> '{root}/cargo.log'
  {lines}
  printf '%s\n' '{{"reason":"build-finished","success":true}}' ;;
esac
"#,
        root = root.display()
    )
}

/// Fake profilers that log their args, `samply_exit` is samply's exit code.
fn with_profilers(env: &Env, samply_exit: i32) {
    let root = env.dir.path().display();
    env.script(
        "samply",
        &format!("printf '%s\\n' \"$*\" >> '{root}/samply.log'\nexit {samply_exit}"),
    );
    env.script(
        "flamegraph",
        &format!("printf '%s\\n' \"$*\" >> '{root}/flamegraph.log'\ntouch \"$2\""),
    );
}

fn setup(artifacts: &'static [(&'static str, &'static str)]) -> Env {
    let env = Env::new_with(|root| cargo(root, artifacts));
    with_profilers(&env, 0);
    env
}

fn tools(env: &Env) -> flakelight_rust_bench::tools::Tools {
    flakelight_rust_bench::tools::Tools {
        samply: env.bin().join("samply").into_os_string(),
        flamegraph: env.bin().join("flamegraph").into_os_string(),
        ..env.tools()
    }
}

fn profile(env: &Env, opts: &ProfileOptions) -> Result<profile::Profiled, Error> {
    profile::run(
        &config("bench-results"),
        &env.workspace(),
        &tools(env),
        opts,
    )
}

fn log(env: &Env, name: &str) -> Vec<String> {
    fs::read_to_string(env.dir.path().join(name))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

const ONE_BENCH: &[(&str, &str)] = &[("demo", "lib"), ("add", "bench")];
const TWO_BENCHES: &[(&str, &str)] = &[("add", "bench"), ("mul", "bench")];

#[test]
fn builds_with_debuginfo_in_its_own_target_dir_then_runs_samply() {
    let env = setup(ONE_BENCH);
    let opts = ProfileOptions {
        extra_args: vec!["fast".into()],
        ..ProfileOptions::default()
    };
    let profiled = profile(&env, &opts).expect("profiled");
    assert_eq!(profiled.flamegraph, None);

    let root = env.dir.path().display().to_string();
    assert_eq!(
        profiled.executable,
        PathBuf::from(format!("{root}/bin/add"))
    );

    let build = log(&env, "cargo.log");
    assert_eq!(build.len(), 1, "{build:?}");
    let fields: Vec<&str> = build[0].split('|').collect();
    assert_eq!(fields[0], "bench -p demo --no-run --message-format=json");
    assert!(
        fields[1].ends_with("/repo"),
        "built in the workspace, got {}",
        fields[1]
    );
    assert_eq!(fields[2], format!("{root}/target/profiling"));
    let ambient = std::env::var("CARGO_PROFILE_BENCH_DEBUG").unwrap_or_else(|_| "true".into());
    assert_eq!(fields[3], ambient, "debuginfo on unless the user chose");

    assert_eq!(
        log(&env, "samply.log"),
        [format!(
            "record {root}/bin/add --bench --profile-time 10 fast"
        )]
    );
    assert!(log(&env, "flamegraph.log").is_empty());
}

#[test]
fn flamegraph_mode_writes_an_svg_next_to_the_build() {
    let env = setup(ONE_BENCH);
    fs::create_dir_all(env.dir.path().join("target/profiling")).expect("mkdir");
    let opts = ProfileOptions {
        flamegraph: true,
        profile_time: 3,
        ..ProfileOptions::default()
    };
    let profiled = profile(&env, &opts).expect("profiled");

    let root = env.dir.path().display().to_string();
    let svg = PathBuf::from(format!("{root}/target/profiling/demo-flamegraph.svg"));
    assert_eq!(profiled.flamegraph, Some(svg.clone()));
    assert!(svg.exists(), "the fake flamegraph writes it");
    assert_eq!(
        log(&env, "flamegraph.log"),
        [format!(
            "-o {} -- {root}/bin/add --bench --profile-time 3",
            svg.display()
        )]
    );
    assert!(log(&env, "samply.log").is_empty());
}

#[test]
fn several_bench_targets_need_a_choice() {
    let env = setup(TWO_BENCHES);
    let err = profile(&env, &ProfileOptions::default());
    let Err(Error::AmbiguousBench(names)) = err else {
        panic!("expected ambiguity, got {err:?}");
    };
    assert_eq!(names, "add, mul");
    assert!(log(&env, "samply.log").is_empty(), "nothing was profiled");

    let chosen = ProfileOptions {
        target: Some("mul".into()),
        ..ProfileOptions::default()
    };
    let profiled = profile(&env, &chosen).expect("profiled");
    assert!(profiled.executable.ends_with("bin/mul"));
}

#[test]
fn no_bench_executables_is_an_error() {
    let env = setup(&[("demo", "lib")]);
    assert!(matches!(
        profile(&env, &ProfileOptions::default()),
        Err(Error::NoBenchExecutable { target: None })
    ));

    let env = setup(ONE_BENCH);
    let wrong = ProfileOptions {
        target: Some("nope".into()),
        ..ProfileOptions::default()
    };
    assert!(matches!(
        profile(&env, &wrong),
        Err(Error::NoBenchExecutable { target: Some(_) })
    ));
    assert!(log(&env, "samply.log").is_empty());
}

#[test]
fn a_failing_build_profiles_nothing() {
    let env = Env::new_with(|root| {
        format!(
            "case \"$1\" in\nmetadata) printf '{{\"target_directory\":\"{}/target\"}}\\n' ;;\nbench) exit 1 ;;\nesac",
            root.display()
        )
    });
    with_profilers(&env, 0);
    assert!(matches!(
        profile(&env, &ProfileOptions::default()),
        Err(Error::CommandFailed { .. })
    ));
    assert!(log(&env, "samply.log").is_empty());
}

#[test]
fn a_failing_profiler_is_an_error() {
    let env = Env::new_with(|root| cargo(root, ONE_BENCH));
    with_profilers(&env, 2);
    assert!(matches!(
        profile(&env, &ProfileOptions::default()),
        Err(Error::CommandFailed { .. })
    ));
}

#[test]
fn a_missing_profiler_is_a_spawn_error() {
    let env = setup(ONE_BENCH);
    let tools = flakelight_rust_bench::tools::Tools {
        samply: env.bin().join("no-such-samply").into_os_string(),
        ..tools(&env)
    };
    let err = profile::run(
        &config("bench-results"),
        &env.workspace(),
        &tools,
        &ProfileOptions::default(),
    );
    assert!(matches!(err, Err(Error::Spawn { .. })), "{err:?}");
}
