//! Warnings for machines that are about to give noisy benchmark numbers.
//!
//! A laptop on battery or a busy box produces numbers that look like
//! regressions but aren't. The checks are pure functions over [`Readings`] so
//! they can be tested, [`probe`] is the only part that touches the machine.

use std::{fmt, fs, path::Path};

use crate::{cmd, error::Error};

/// What to do about a machine that is not quiet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    /// Don't even look.
    #[default]
    Skip,
    /// Print warnings and carry on.
    Warn,
    /// Print warnings and refuse to run.
    Strict,
}

/// Things measured on the machine that matter for benchmarks.
#[derive(Debug, Clone, PartialEq)]
pub struct Readings {
    /// Running on battery power, cpus are throttled.
    pub on_battery: bool,
    /// Linux cpufreq governor of the first cpu, if there is one.
    pub governor: Option<String>,
    /// 1 minute load average if it could be read.
    pub load_1m: Option<f64>,
    /// Logical cpus.
    pub cpus: u32,
}

/// One reason numbers from this machine can't be trusted.
#[derive(Debug, Clone, PartialEq)]
pub enum Warning {
    /// Running on battery power.
    OnBattery,
    /// The cpu governor isn't `performance`.
    Governor(String),
    /// More than half the cpus worth of load.
    HighLoad {
        /// 1 minute load average.
        load: f64,
        /// Logical cpus.
        cpus: u32,
    },
}

impl fmt::Display for Warning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OnBattery => write!(f, "on battery power, cpu clocks will be throttled"),
            Self::Governor(governor) => write!(
                f,
                "cpu governor is {governor} not performance, numbers will be noisy"
            ),
            Self::HighLoad { load, cpus } => write!(
                f,
                "1 minute load average is {load} on {cpus} cpus, something else is busy"
            ),
        }
    }
}

/// Everything wrong with `readings`. Load is only a problem above half of the
/// cpus, exactly half is fine.
///
/// ```
/// use flakelight_rust_bench::preflight::{assess, Readings, Warning};
///
/// let quiet = Readings { on_battery: false, governor: None, load_1m: Some(0.5), cpus: 8 };
/// assert!(assess(&quiet).is_empty());
///
/// let busy = Readings { load_1m: Some(6.0), ..quiet };
/// assert_eq!(assess(&busy), [Warning::HighLoad { load: 6.0, cpus: 8 }]);
/// ```
#[must_use]
pub fn assess(readings: &Readings) -> Vec<Warning> {
    let battery = readings.on_battery.then_some(Warning::OnBattery);
    let governor = readings
        .governor
        .as_ref()
        .filter(|governor| governor.as_str() != "performance")
        .map(|governor| Warning::Governor(governor.clone()));
    let load = readings
        .load_1m
        .filter(|load| *load > f64::from(readings.cpus) / 2.0)
        .map(|load| Warning::HighLoad {
            load,
            cpus: readings.cpus,
        });

    [battery, governor, load].into_iter().flatten().collect()
}

/// Applies `mode` to `readings`: warnings are printed to stderr unless
/// skipping, and strict mode turns any of them into an error.
///
/// # Errors
///
/// [`Error::NotQuiet`] in [`Mode::Strict`] if there is anything to warn about.
pub fn check(mode: Mode, readings: &Readings) -> Result<Vec<Warning>, Error> {
    if mode == Mode::Skip {
        return Ok(Vec::new());
    }

    let warnings = assess(readings);
    warnings
        .iter()
        .for_each(|warning| eprintln!("warning: {warning}"));
    if mode == Mode::Strict && !warnings.is_empty() {
        return Err(Error::NotQuiet(
            warnings.iter().map(ToString::to_string).collect(),
        ));
    }
    Ok(warnings)
}

/// Reads the real [`Readings`] of this machine. Anything that can't be read
/// is left out rather than guessed.
#[must_use]
pub fn probe() -> Readings {
    let macos = cfg!(target_os = "macos");
    let linux = cfg!(target_os = "linux");

    Readings {
        on_battery: macos
            && cmd::capture_quiet("pmset", &["-g", "batt"])
                .is_some_and(|out| parse_pmset_on_battery(&out)),
        governor: if linux {
            first_governor(Path::new("/sys/devices/system/cpu"))
        } else {
            None
        },
        load_1m: if linux {
            fs::read_to_string("/proc/loadavg")
                .ok()
                .and_then(|out| parse_proc_loadavg(&out))
        } else {
            cmd::capture_quiet("uptime", &[] as &[&str]).and_then(|out| parse_uptime(&out))
        },
        cpus: std::thread::available_parallelism()
            .ok()
            .and_then(|n| u32::try_from(n.get()).ok())
            .unwrap_or(1),
    }
}

/// Whether `pmset -g batt` says the machine runs on battery.
#[must_use]
pub fn parse_pmset_on_battery(pmset: &str) -> bool {
    pmset.contains("Battery Power")
}

/// 1 minute load of a `/proc/loadavg`, e.g. `0.52 0.58 0.59 1/467 12345`.
#[must_use]
pub fn parse_proc_loadavg(loadavg: &str) -> Option<f64> {
    loadavg.split_whitespace().next()?.parse().ok()
}

/// 1 minute load of `uptime` output. Handles the macOS `load averages: 2.35
/// 2.10 1.99`, the Linux `load average: 0.15, 0.10, 0.05` and locales that
/// print a decimal comma.
#[must_use]
pub fn parse_uptime(uptime: &str) -> Option<f64> {
    let (_, after) = uptime.split_once("load average")?;
    let (_, numbers) = after.split_once(':')?;
    numbers
        .split_whitespace()
        .next()?
        .trim_end_matches(',')
        .replace(',', ".")
        .parse()
        .ok()
}

/// The cpufreq governor of the lowest numbered cpu under `cpu_dir`, which is
/// `/sys/devices/system/cpu` on Linux. The directory also has `cpufreq` and
/// `cpuidle` entries that aren't cpus.
#[must_use]
pub fn first_governor(cpu_dir: &Path) -> Option<String> {
    let mut cpus: Vec<(u32, std::path::PathBuf)> = fs::read_dir(cpu_dir)
        .ok()?
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name();
            let number = name.to_str()?.strip_prefix("cpu")?.parse().ok()?;
            Some((number, entry.path()))
        })
        .collect();
    cpus.sort();

    cpus.into_iter().find_map(|(_, path)| {
        fs::read_to_string(path.join("cpufreq/scaling_governor"))
            .ok()
            .map(|governor| governor.trim().to_owned())
            .filter(|governor| !governor.is_empty())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quiet() -> Readings {
        Readings {
            on_battery: false,
            governor: Some("performance".into()),
            load_1m: Some(0.1),
            cpus: 8,
        }
    }

    #[test]
    fn a_quiet_machine_has_no_warnings() {
        assert!(assess(&quiet()).is_empty());
    }

    #[test]
    fn unknown_readings_are_not_warnings() {
        let unknown = Readings {
            on_battery: false,
            governor: None,
            load_1m: None,
            cpus: 8,
        };
        assert!(assess(&unknown).is_empty());
    }

    #[test]
    fn each_problem_is_reported() {
        let noisy = Readings {
            on_battery: true,
            governor: Some("powersave".into()),
            load_1m: Some(7.5),
            cpus: 8,
        };
        assert_eq!(
            assess(&noisy),
            [
                Warning::OnBattery,
                Warning::Governor("powersave".into()),
                Warning::HighLoad { load: 7.5, cpus: 8 },
            ]
        );
    }

    #[test]
    fn load_is_only_a_problem_above_half_the_cpus() {
        let at = |load| Readings {
            load_1m: Some(load),
            ..quiet()
        };
        assert!(assess(&at(4.0)).is_empty(), "exactly half is fine");
        assert_eq!(assess(&at(4.01)).len(), 1);
    }

    #[test]
    fn warnings_read_like_the_old_script() {
        assert_eq!(
            Warning::OnBattery.to_string(),
            "on battery power, cpu clocks will be throttled"
        );
        assert_eq!(
            Warning::Governor("powersave".into()).to_string(),
            "cpu governor is powersave not performance, numbers will be noisy"
        );
        assert_eq!(
            Warning::HighLoad {
                load: 163.3,
                cpus: 16
            }
            .to_string(),
            "1 minute load average is 163.3 on 16 cpus, something else is busy"
        );
    }

    #[test]
    fn skip_never_complains_even_about_a_noisy_machine() {
        let noisy = Readings {
            on_battery: true,
            ..quiet()
        };
        assert!(check(Mode::Skip, &noisy).expect("skipped").is_empty());
    }

    #[test]
    fn warn_reports_but_carries_on() {
        let noisy = Readings {
            on_battery: true,
            ..quiet()
        };
        assert_eq!(
            check(Mode::Warn, &noisy).expect("warn is not fatal"),
            [Warning::OnBattery]
        );
    }

    #[test]
    fn strict_fails_a_noisy_machine_and_passes_a_quiet_one() {
        let noisy = Readings {
            on_battery: true,
            load_1m: Some(100.0),
            ..quiet()
        };
        let Err(Error::NotQuiet(reasons)) = check(Mode::Strict, &noisy) else {
            panic!("strict must fail");
        };
        assert_eq!(reasons.len(), 2);
        assert!(reasons[0].contains("battery"));
        assert!(check(Mode::Strict, &quiet()).expect("quiet").is_empty());
    }

    #[test]
    fn pmset_output() {
        assert!(parse_pmset_on_battery(
            "Now drawing from 'Battery Power'\n -InternalBattery-0 (id=1) 80%; discharging"
        ));
        assert!(!parse_pmset_on_battery(
            "Now drawing from 'AC Power'\n -InternalBattery-0 (id=1) 80%; charging"
        ));
    }

    #[test]
    fn proc_loadavg() {
        assert_eq!(
            parse_proc_loadavg("0.52 0.58 0.59 1/467 12345\n"),
            Some(0.52)
        );
        assert_eq!(parse_proc_loadavg(""), None);
        assert_eq!(parse_proc_loadavg("lots"), None);
    }

    #[test]
    fn uptime_on_macos_and_linux() {
        let mac = "23:21  up 3 days,  4:05, 7 users, load averages: 2.35 2.10 1.99";
        assert_eq!(parse_uptime(mac), Some(2.35));
        let linux = " 23:21:11 up 3 days,  4:05,  1 user,  load average: 0.15, 0.10, 0.05";
        assert_eq!(parse_uptime(linux), Some(0.15));
    }

    #[test]
    fn uptime_with_a_decimal_comma() {
        let mac = "23:21  up 3 days, load averages: 2,35 2,10 1,99";
        assert_eq!(parse_uptime(mac), Some(2.35));
        let linux = "up 3 days, load average: 0,15, 0,10, 0,05";
        assert_eq!(parse_uptime(linux), Some(0.15));
    }

    #[test]
    fn uptime_garbage_is_none() {
        assert_eq!(parse_uptime("no numbers here"), None);
        assert_eq!(parse_uptime("load average: lots"), None);
        assert_eq!(parse_uptime(""), None);
    }

    fn cpu_dir(governors: &[(&str, Option<&str>)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("tempdir");
        for (name, governor) in governors {
            let cpu = dir.path().join(name);
            fs::create_dir_all(cpu.join("cpufreq")).expect("mkdir");
            if let Some(governor) = governor {
                fs::write(
                    cpu.join("cpufreq/scaling_governor"),
                    format!("{governor}\n"),
                )
                .expect("write");
            }
        }
        dir
    }

    #[test]
    fn the_lowest_numbered_cpus_governor_is_used() {
        // cpu10 sorts before cpu2 as text, the number must win.
        let dir = cpu_dir(&[
            ("cpu10", Some("powersave")),
            ("cpu2", Some("schedutil")),
            ("cpu1", Some("performance")),
            ("cpufreq", Some("not-a-cpu")),
            ("cpuidle", Some("not-a-cpu")),
        ]);
        assert_eq!(first_governor(dir.path()).as_deref(), Some("performance"));
    }

    #[test]
    fn cpus_without_cpufreq_are_skipped() {
        let dir = cpu_dir(&[("cpu0", None), ("cpu1", Some("ondemand"))]);
        assert_eq!(first_governor(dir.path()).as_deref(), Some("ondemand"));
    }

    #[test]
    fn no_governor_anywhere_is_none() {
        let dir = cpu_dir(&[("cpu0", None)]);
        assert_eq!(first_governor(dir.path()), None);
        assert_eq!(first_governor(Path::new("/definitely/not/here")), None);
    }

    #[test]
    fn probing_this_machine_gives_sane_numbers() {
        let readings = probe();
        assert!(readings.cpus >= 1);
        assert!(readings.load_1m.is_none_or(|load| load >= 0.0));
    }
}
