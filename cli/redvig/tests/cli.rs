use std::path::PathBuf;
use std::process::Command;

use runfiles::Runfiles;

fn binary_path() -> PathBuf {
    // Bazel: REDVIG_BIN is an rlocationpath for the :redvig binary. Resolve it
    // through the rules_rust runfiles library, which handles Windows runfiles
    // layouts, .exe artifact names and forward-slash paths.
    if let Ok(p) = std::env::var("REDVIG_BIN") {
        let repo = option_env!("REPOSITORY_NAME")
            .expect("REPOSITORY_NAME is not set: REDVIG_BIN is only set by Bazel");
        let r = Runfiles::create().expect("failed to locate Bazel runfiles");
        let path = r
            .rlocation_from(&p, repo)
            .unwrap_or_else(|| panic!("failed to locate the redvig binary in runfiles: {p}"));
        assert!(
            path.exists(),
            "redvig binary not found at {} (from runfile {p})",
            path.display()
        );
        return path;
    }
    // Cargo fallback: the binary under test is next to the test binary.
    if let Some(p) = option_env!("CARGO_BIN_EXE_redvig") {
        return PathBuf::from(p);
    }
    panic!("cannot find the redvig binary: set REDVIG_BIN (bazel) or build with cargo (CARGO_BIN_EXE_redvig)")
}

/// The effective version the built binary must print.
///
/// Bazel: the `//cli:effective_version` file (the same value the build passes
/// to the binary at compile time). Cargo: the fallback the binary derives
/// from cli/VERSION — `<major>-dev`.
fn expected_version() -> String {
    if let Ok(p) = std::env::var("REDVIG_VERSION_FILE") {
        let repo = option_env!("REPOSITORY_NAME")
            .expect("REPOSITORY_NAME is not set: REDVIG_VERSION_FILE is only set by Bazel");
        let r = Runfiles::create().expect("failed to locate Bazel runfiles");
        let path = r
            .rlocation_from(&p, repo)
            .unwrap_or_else(|| panic!("failed to locate the effective version file in runfiles: {p}"));
        return std::fs::read_to_string(path)
            .expect("failed to read the effective version file");
    }
    let major = include_str!("../../VERSION").trim();
    format!("{major}-dev")
}

fn run(args: &[&str]) -> std::process::Output {
    Command::new(binary_path())
        .args(args)
        .output()
        .expect("failed to run the redvig binary")
}

#[test]
fn version_prints_the_effective_version() {
    let expected = expected_version();
    let out = run(&["--version"]);
    assert!(out.status.success(), "--version should exit 0: {out:?}");
    assert_eq!(String::from_utf8_lossy(&out.stdout), expected);
    assert!(out.stderr.is_empty());
}

#[test]
fn help_prints_usage_on_stdout_and_exits_zero() {
    for flag in ["--help", "-h", "help"] {
        let out = run(&[flag]);
        assert!(out.status.success(), "{flag} should exit 0");
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(stdout.contains("Usage:"), "{flag} should print usage on stdout");
        assert!(stdout.contains("Commands:"), "{flag} should list the commands");
        assert!(stdout.contains("Exit codes:"), "{flag} should list the exit codes");
        assert!(out.stderr.is_empty());
    }
}

#[test]
fn no_args_prints_usage_on_stderr_and_exits_2() {
    let out = run(&[]);
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty(), "diagnostics never go to stdout");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("Usage:"), "usage should go to stderr");
}

#[test]
fn short_v_prints_the_effective_version() {
    let expected = expected_version();
    let out = run(&["-V"]);
    assert!(out.status.success(), "-V should exit 0: {out:?}");
    assert_eq!(String::from_utf8_lossy(&out.stdout), expected);
    assert!(out.stderr.is_empty());
}

#[test]
fn extra_args_after_version_exit_2() {
    let out = run(&["--version", "extra"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("unexpected argument"));
    assert!(stderr.contains("Usage:"));

    let out = run(&["-V", "extra"]);
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn extra_args_after_help_exit_2() {
    for flag in ["--help", "-h", "help"] {
        let out = run(&[flag, "extra"]);
        assert_eq!(out.status.code(), Some(2), "{flag} extra should exit 2");
        assert!(out.stdout.is_empty());
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains("Usage:"));
    }
}

#[test]
fn unknown_command_prints_error_and_usage_on_stderr_exits_2() {
    let out = run(&["definitely-not-a-command"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty(), "diagnostics never go to stdout");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("error: unknown command 'definitely-not-a-command'"));
    assert!(stderr.contains("Usage:"));
}
