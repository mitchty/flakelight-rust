//! Collecting [`Machine`] info. Everything but `rustc` is best effort, a
//! missing `sysctl` shouldn't stop a benchmark from being recorded.

use std::{ffi::OsStr, fs};

use crate::{cmd, schema::Machine, tools::Tools};

const UNKNOWN: &str = "unknown";

impl Machine {
    /// Probes the machine we are running on. `id_override` replaces the
    /// generated `os-arch-host` id, a ci runner wants a stable name that
    /// doesn't change with its container hostname.
    #[must_use]
    pub fn detect(tools: &Tools, id_override: Option<&str>) -> Self {
        let Uname {
            os,
            kernel,
            arch,
            host,
        } = Uname::probe();

        let (cpu, mem_bytes) = match os.as_str() {
            "Darwin" => (
                cmd::capture_quiet("sysctl", &["-n", "machdep.cpu.brand_string"]),
                cmd::capture_quiet("sysctl", &["-n", "hw.memsize"]).and_then(|s| s.parse().ok()),
            ),
            "Linux" => (
                fs::read_to_string("/proc/cpuinfo")
                    .ok()
                    .and_then(|s| parse_cpuinfo_model(&s)),
                fs::read_to_string("/proc/meminfo")
                    .ok()
                    .and_then(|s| parse_meminfo_bytes(&s)),
            ),
            _ => (None, None),
        };

        Self {
            id: id_override.map_or_else(|| machine_id(&os, &arch, &host), str::to_owned),
            os,
            kernel,
            arch,
            cpu: cpu.unwrap_or_else(|| UNKNOWN.to_owned()),
            cpus: std::thread::available_parallelism()
                .ok()
                .and_then(|n| u32::try_from(n.get()).ok()),
            mem_bytes,
            rustc: rustc_version(&tools.rustc),
        }
    }
}

/// What `uname` says about this machine.
struct Uname {
    os: String,
    kernel: String,
    arch: String,
    /// Host name without its domain.
    host: String,
}

impl Uname {
    fn probe() -> Self {
        let uname =
            |flag: &str| cmd::capture_quiet("uname", &[flag]).unwrap_or_else(|| UNKNOWN.to_owned());
        Self {
            os: uname("-s"),
            kernel: uname("-r"),
            arch: uname("-m"),
            host: short_host(&uname("-n")).to_owned(),
        }
    }
}

/// The id results are filed under: `id_override` if given, else the generated
/// `os-arch-host`. Cheaper than [`Machine::detect`] for callers that only need
/// to find the results directory.
#[must_use]
pub fn resolve_id(id_override: Option<&str>) -> String {
    id_override.map_or_else(
        || {
            let uname = Uname::probe();
            machine_id(&uname.os, &uname.arch, &uname.host)
        },
        str::to_owned,
    )
}

fn rustc_version(rustc: &OsStr) -> String {
    cmd::capture_quiet(rustc, &["--version"]).unwrap_or_else(|| UNKNOWN.to_owned())
}

/// Host name without its domain, `box.example.com` is `box`.
fn short_host(nodename: &str) -> &str {
    nodename.split('.').next().unwrap_or(nodename)
}

/// The default machine id, lowercase `os-arch-host` with spaces dashed so it
/// is safe as a directory name.
///
/// ```
/// use flakelight_rust_bench::machine::machine_id;
///
/// assert_eq!(machine_id("Darwin", "arm64", "My Box"), "darwin-arm64-my-box");
/// ```
#[must_use]
pub fn machine_id(os: &str, arch: &str, host: &str) -> String {
    format!("{os}-{arch}-{host}")
        .to_lowercase()
        .replace(char::is_whitespace, "-")
}

/// First `model name` of a `/proc/cpuinfo`. Not every architecture has one,
/// arm doesn't.
#[must_use]
pub fn parse_cpuinfo_model(cpuinfo: &str) -> Option<String> {
    cpuinfo
        .lines()
        .filter_map(|line| line.split_once(':'))
        .find(|(key, _)| key.trim() == "model name")
        .map(|(_, value)| value.trim().to_owned())
        .filter(|model| !model.is_empty())
}

/// `MemTotal` of a `/proc/meminfo` in bytes.
#[must_use]
pub fn parse_meminfo_bytes(meminfo: &str) -> Option<u64> {
    let kib: u64 = meminfo
        .lines()
        .find_map(|line| line.strip_prefix("MemTotal:"))?
        .split_whitespace()
        .next()?
        .parse()
        .ok()?;
    kib.checked_mul(1024)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_lowercase_and_path_safe() {
        assert_eq!(
            machine_id("Linux", "x86_64", "Build Box"),
            "linux-x86_64-build-box"
        );
    }

    #[test]
    fn hosts_lose_their_domain() {
        assert_eq!(short_host("mbp.home.arpa"), "mbp");
        assert_eq!(short_host("mbp"), "mbp");
        assert_eq!(short_host(""), "");
    }

    #[test]
    fn cpuinfo_model_is_the_first_model_name() {
        let cpuinfo = "processor\t: 0\nvendor_id\t: GenuineIntel\n\
                       model name\t: Intel(R) Xeon(R) CPU @ 2.20GHz\n\
                       processor\t: 1\nmodel name\t: other\n";
        assert_eq!(
            parse_cpuinfo_model(cpuinfo).as_deref(),
            Some("Intel(R) Xeon(R) CPU @ 2.20GHz")
        );
    }

    #[test]
    fn cpuinfo_without_a_model_name_is_none() {
        // arm64 style.
        assert_eq!(
            parse_cpuinfo_model("processor : 0\nBogoMIPS : 50.00\n"),
            None
        );
        assert_eq!(parse_cpuinfo_model("model name :\n"), None);
        assert_eq!(parse_cpuinfo_model(""), None);
    }

    #[test]
    fn meminfo_total_is_converted_to_bytes() {
        let meminfo = "MemTotal:       16384000 kB\nMemFree:         1000 kB\n";
        assert_eq!(parse_meminfo_bytes(meminfo), Some(16_384_000 * 1024));
    }

    #[test]
    fn meminfo_garbage_is_none() {
        assert_eq!(parse_meminfo_bytes("MemFree: 1 kB\n"), None);
        assert_eq!(parse_meminfo_bytes("MemTotal: lots kB\n"), None);
        assert_eq!(parse_meminfo_bytes(""), None);
    }

    #[test]
    fn override_beats_the_generated_id() {
        let machine = Machine::detect(&Tools::default(), Some("runner-1"));
        assert_eq!(machine.id, "runner-1");
        assert_eq!(resolve_id(Some("runner-1")), "runner-1");
    }

    #[test]
    fn resolve_id_matches_what_detect_records() {
        assert_eq!(
            resolve_id(None),
            Machine::detect(&Tools::default(), None).id
        );
    }

    #[test]
    fn detect_fills_in_the_basics() {
        let machine = Machine::detect(&Tools::default(), None);
        assert!(!machine.os.is_empty());
        assert!(machine.id.starts_with(&machine.os.to_lowercase()));
        assert!(machine.cpus.is_some_and(|n| n > 0));
    }

    #[test]
    fn a_missing_rustc_is_unknown_not_an_error() {
        let tools = Tools {
            rustc: "definitely-not-rustc-xyz".into(),
            ..Tools::default()
        };
        assert_eq!(Machine::detect(&tools, None).rustc, "unknown");
    }
}
