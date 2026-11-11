//! End to end tests of `record::run` against a real git repo and a fake
//! `cargo` that plays back a captured cargo-criterion run.

mod common;

use std::fs;

use common::{Env, config, files_in, now, opts, playback};
use flakelight_rust_bench::{
    SCHEMA_VERSION,
    error::Error,
    preflight::{Mode, Readings},
    record::{self, RunOptions},
    schema::ResultsFile,
    tools::Tools,
};

#[test]
fn records_a_clean_run() {
    let env = Env::new(&playback());
    let recorded = env
        .run(&config("bench-results"), &opts())
        .expect("runs")
        .expect("recorded");

    let dir = env.repo().join("bench-results/demo/testbox");
    let expected = format!("20010909T014640Z-{}.json", &recorded.file.git.rev[..10]);
    assert_eq!(files_in(&dir), [expected.as_str()]);
    assert_eq!(
        recorded.path.canonicalize().expect("exists"),
        dir.canonicalize().expect("exists").join(&expected)
    );

    let on_disk = ResultsFile::read(&recorded.path).expect("readable");
    assert_eq!(on_disk, recorded.file);
    assert_eq!(on_disk.schema, SCHEMA_VERSION);
    assert_eq!(on_disk.name, "demo");
    assert_eq!(on_disk.cargo_args, "-p demo");
    assert_eq!(on_disk.recorded_at, "20010909T014640Z");
    assert_eq!(on_disk.machine.id, "testbox");
    assert_eq!(on_disk.machine.rustc, "rustc 0.0.0-test");
    assert!(!on_disk.git.dirty);
    assert!(on_disk.benchmarks.contains_key("add"));
}

#[test]
fn recording_does_not_make_the_next_run_dirty() {
    let env = Env::new(&playback());
    env.run(&config("bench-results"), &opts())
        .expect("first run");
    let second = env
        .run(&config("bench-results"), &opts())
        .expect("second run")
        .expect("recorded");
    assert!(!second.file.git.dirty, "results dir must be ignored");
}

#[test]
fn a_dirty_checkout_gets_a_dirty_name() {
    let env = Env::new(&playback());
    fs::write(env.repo().join("tracked"), "two\n").expect("write");
    let recorded = env
        .run(&config("bench-results"), &opts())
        .expect("runs")
        .expect("recorded");
    assert!(recorded.file.git.dirty);
    assert!(
        recorded
            .path
            .file_name()
            .is_some_and(|n| n.to_string_lossy().ends_with("-dirty.json"))
    );
}

#[test]
fn results_can_live_outside_the_workspace() {
    let env = Env::new(&playback());
    let outside = env.dir.path().join("elsewhere");
    let recorded = env
        .run(&config(&outside), &opts())
        .expect("runs")
        .expect("recorded");
    assert!(recorded.path.starts_with(&outside));
    assert!(!env.repo().join("bench-results").exists());
    assert!(!recorded.file.git.dirty);
}

#[test]
fn the_machine_id_names_the_directory() {
    let env = Env::new(&playback());
    let other = RunOptions {
        machine_id: Some("runner-1".into()),
        ..RunOptions::default()
    };
    env.run(&config("bench-results"), &other).expect("runs");
    assert_eq!(
        files_in(&env.repo().join("bench-results/demo")),
        ["runner-1"]
    );
}

#[test]
fn extra_args_reach_criterion_after_the_configured_ones() {
    // The fake prints its args to a file next to the repo, then the fixture.
    let log = "args.log";
    let env = Env::new(&format!(
        "printf '%s\\n' \"$*\" > '../{log}'\n{}",
        playback()
    ));
    let with_filter = RunOptions {
        extra_args: vec!["--bench".into(), "add".into()],
        ..opts()
    };
    env.run(&config("bench-results"), &with_filter)
        .expect("runs");
    let args = fs::read_to_string(env.dir.path().join(log)).expect("log");
    assert_eq!(
        args.trim(),
        "criterion -p demo --bench add --message-format=json"
    );
}

#[test]
fn criterion_failing_records_nothing() {
    let env = Env::new("exit 3");
    let err = env.run(&config("bench-results"), &opts());
    assert!(matches!(err, Err(Error::CommandFailed { .. })), "{err:?}");
    assert!(!env.repo().join("bench-results").exists());
}

#[test]
fn no_benchmarks_records_nothing() {
    let env = Env::new("printf '{\"reason\":\"group-complete\",\"benchmarks\":[]}\\n'");
    let err = env.run(&config("bench-results"), &opts());
    assert!(matches!(err, Err(Error::NoBenchmarks)), "{err:?}");
    assert!(!env.repo().join("bench-results").exists());
}

#[test]
fn garbage_output_records_nothing() {
    let env = Env::new("printf 'this is not json\\n'");
    let err = env.run(&config("bench-results"), &opts());
    assert!(
        matches!(err, Err(Error::CriterionJson { line: 1, .. })),
        "{err:?}"
    );
    assert!(!env.repo().join("bench-results").exists());
}

#[test]
fn a_missing_cargo_is_a_spawn_error() {
    let env = Env::new(&playback());
    let tools = Tools {
        cargo: env.bin().join("no-such-cargo").into_os_string(),
        ..env.tools()
    };
    let err = record::run(
        &config("bench-results"),
        &env.workspace(),
        &tools,
        &opts(),
        now(),
    );
    assert!(matches!(err, Err(Error::Spawn { .. })), "{err:?}");
}

#[test]
fn no_record_runs_cargo_and_writes_nothing() {
    let env = Env::new(&format!(
        "printf '%s\\n' \"$*\" > '../args.log'\n{}",
        playback()
    ));
    let plain = RunOptions {
        record: false,
        ..opts()
    };
    assert_eq!(
        env.run(&config("bench-results"), &plain).expect("runs"),
        None
    );
    assert!(!env.repo().join("bench-results").exists());
    // And without the json flag, it is plain `cargo criterion`.
    let args = fs::read_to_string(env.dir.path().join("args.log")).expect("log");
    assert_eq!(args.trim(), "criterion -p demo");
}

#[test]
fn no_record_still_reports_a_failing_cargo() {
    let env = Env::new("exit 2");
    let plain = RunOptions {
        record: false,
        ..opts()
    };
    assert!(matches!(
        env.run(&config("bench-results"), &plain),
        Err(Error::CommandFailed { .. })
    ));
}

fn noisy() -> Readings {
    Readings {
        on_battery: true,
        governor: Some("powersave".into()),
        load_1m: Some(50.0),
        cpus: 4,
    }
}

fn quiet() -> Readings {
    Readings {
        on_battery: false,
        governor: Some("performance".into()),
        load_1m: Some(0.1),
        cpus: 4,
    }
}

/// A fake cargo that notes it was called, then plays back the fixture.
fn marking_cargo() -> String {
    format!("touch ../called\n{}", playback())
}

fn preflight_opts(mode: Mode, readings: Readings) -> RunOptions {
    RunOptions {
        preflight: mode,
        readings: Some(readings),
        ..opts()
    }
}

#[test]
fn strict_preflight_on_a_noisy_machine_stops_before_running_anything() {
    let env = Env::new(&marking_cargo());
    let err = env.run(
        &config("bench-results"),
        &preflight_opts(Mode::Strict, noisy()),
    );
    let Err(Error::NotQuiet(reasons)) = err else {
        panic!("expected NotQuiet, got {err:?}");
    };
    assert_eq!(reasons.len(), 3, "{reasons:?}");
    assert!(
        !env.dir.path().join("called").exists(),
        "cargo must not even start"
    );
    assert!(!env.repo().join("bench-results").exists());
}

#[test]
fn warn_preflight_on_a_noisy_machine_still_records() {
    let env = Env::new(&marking_cargo());
    let recorded = env
        .run(
            &config("bench-results"),
            &preflight_opts(Mode::Warn, noisy()),
        )
        .expect("warnings are not fatal");
    assert!(recorded.is_some());
    assert!(env.dir.path().join("called").exists());
}

#[test]
fn skipped_preflight_ignores_even_strict_levels_of_noise() {
    let env = Env::new(&marking_cargo());
    let recorded = env
        .run(
            &config("bench-results"),
            &preflight_opts(Mode::Skip, noisy()),
        )
        .expect("not even looked at");
    assert!(recorded.is_some());
}

#[test]
fn strict_preflight_on_a_quiet_machine_records() {
    let env = Env::new(&marking_cargo());
    let recorded = env
        .run(
            &config("bench-results"),
            &preflight_opts(Mode::Strict, quiet()),
        )
        .expect("quiet machine passes");
    assert!(recorded.is_some());
}

#[test]
fn unrecorded_runs_do_not_preflight() {
    let env = Env::new(&marking_cargo());
    let plain = RunOptions {
        record: false,
        ..preflight_opts(Mode::Strict, noisy())
    };
    assert_eq!(
        env.run(&config("bench-results"), &plain).expect("runs"),
        None
    );
}
