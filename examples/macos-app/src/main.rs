//! Fake gui "app" that just runs osascript to start a dialog window. Can also
//! add `--print` to write the same text to stdout to validate what this does.

use std::path::Path;
use std::process::{Command, ExitCode};
use std::{env, fs};

/// The `.app` directory `exe` lives in, if any.
fn enclosing_bundle(exe: &Path) -> Option<&Path> {
    exe.ancestors()
        .find(|p| p.extension().is_some_and(|e| e == "app"))
}

/// Example of finding the resource dir in a macos app bundle. Finder/open
/// starts apps with CWD /, so have to find thigns relative to the binary
/// itself. aka `Contents/MacOS/exe` -> `Contents/Resources`.
fn resource(exe: &Path, name: &str) -> Option<String> {
    let resources = exe.parent()?.parent()?.join("Resources");
    fs::read_to_string(resources.join(name)).ok()
}

fn describe(exe: &Path) -> String {
    let location = match enclosing_bundle(exe) {
        Some(bundle) => format!("Running from within the app bundle {}", bundle.display()),
        None => format!("Not in an app bundle running as {}", exe.display()),
    };
    match resource(exe, "greeting.txt") {
        Some(greeting) => format!("{location}\n{}", greeting.trim_end()),
        None => location,
    }
}

fn applescript_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        if c == '\\' || c == '"' {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
}

fn main() -> ExitCode {
    let exe = match env::current_exe().and_then(fs::canonicalize) {
        Ok(exe) => exe,
        Err(e) => {
            eprintln!("appdemo: can't find own executable: {e}");
            return ExitCode::FAILURE;
        }
    };
    let message = describe(&exe);

    if env::args().skip(1).any(|a| a == "--print") {
        println!("{message}");
        return ExitCode::SUCCESS;
    }

    let script = format!(
        "display dialog {} with title \"appdemo\" buttons {{\"OK\"}} default button \"OK\"",
        applescript_quote(&message)
    );
    match Command::new("osascript").arg("-e").arg(script).status() {
        Ok(status) if status.success() => ExitCode::SUCCESS,
        Ok(status) => {
            eprintln!("appdemo: osascript failed: {status}");
            ExitCode::FAILURE
        }
        Err(e) => {
            eprintln!("appdemo: can't run osascript: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn can_find_the_enclosing_bundle() {
        let exe = Path::new("/x/Applications/App Demo.app/Contents/MacOS/appdemo");
        assert_eq!(
            enclosing_bundle(exe),
            Some(Path::new("/x/Applications/App Demo.app"))
        );
    }

    #[test]
    fn no_bundle_for_a_plain_binary() {
        assert_eq!(enclosing_bundle(Path::new("/x/bin/appdemo")), None);
        assert!(describe(Path::new("/x/bin/appdemo")).starts_with("Not in an app bundle"));
    }

    #[test]
    fn quotes_applescript_strings() {
        assert_eq!(applescript_quote(r#"a "b" \c"#), r#""a \"b\" \\c""#);
    }
}
