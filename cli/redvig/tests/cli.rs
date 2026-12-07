use std::path::{Path, PathBuf};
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

/// A unique temp dir for one test. No env-var mutation: HOME/USERPROFILE is
/// passed to the child process only.
fn temp_home(name: &str) -> PathBuf {
    let unique = format!(
        "redvig-cli-test-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
    );
    let dir = std::env::temp_dir().join(unique);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn run_with_home(home: &Path, args: &[&str], extra_env: &[(&str, &str)]) -> std::process::Output {
    let mut cmd = Command::new(binary_path());
    cmd.args(args);
    // Controlled env: no real dirs appear on PATH, no real HOME is used.
    let fake_path = home.join("bin").join("redvig-fake").to_string_lossy().into_owned();
    cmd.env_clear()
        .env("PATH", fake_path)
        .env("HOME", home);
    // Windows: the home is %USERPROFILE%, not HOME.
    if cfg!(windows) {
        cmd.env("USERPROFILE", home);
        cmd.env("HOME", home); // belt and braces
        // Prevent the real registry from being touched by the default seam.
        cmd.env("REDVIG_NO_PATH_REGISTRATION", "1");
    }
    for (k, v) in extra_env {
        cmd.env(k, v);
    }
    cmd.output().expect("failed to run the redvig binary")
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
        assert!(stdout.contains("redvig --version"), "{flag} should describe the commands");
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
fn unknown_command_prints_error_and_usage_on_stderr_exits_2() {
    let out = run(&["definitely-not-a-command"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty(), "diagnostics never go to stdout");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("error: unknown command 'definitely-not-a-command'"));
    assert!(stderr.contains("Usage:"));
}

#[test]
fn unknown_install_target_exits_2_with_error_and_usage() {
    let out = run(&["install", "claude"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("ERROR: unknown install target: claude"), "{stderr}");
    assert!(stderr.contains("Usage:"), "{stderr}");
}

#[test]
fn install_without_target_is_a_usage_error() {
    let out = run(&["install"]);
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("Usage:"), "{stderr}");
}

#[test]
fn extra_args_after_version_exit_2() {
    let out = run(&["--version", "extra"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("unexpected argument"));
    assert!(stderr.contains("Usage:"));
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

// ---------------------------------------------------------------------
// install redvig
// ---------------------------------------------------------------------

/// A fake core: the temp binary the launcher exec's.
fn fake_core(home: &Path) -> PathBuf {
    let binaries = home.join("binaries").join("redvig-linux-x64-0.1.0-abcdef123456");
    std::fs::create_dir_all(&binaries).unwrap();
    let core = binaries.join(if cfg!(windows) { "redvig.exe" } else { "redvig" });
    std::fs::write(&core, "#!/bin/sh\nexit 0\n").unwrap();
    core
}

fn install_env(home: &Path) -> (std::collections::HashMap<String, String>, PathBuf) {
    let core = fake_core(home);
    let mut env = std::collections::HashMap::new();
    env.insert("REDVIG_MODULES".to_string(), "redvig".to_string());
    env.insert("REDVIG_MODULE_REDVIG".to_string(), core.to_string_lossy().to_string());
    (env, core)
}

#[cfg(unix)]
#[test]
fn install_redvig_writes_launcher_is_idempotent_and_prints_info() {
    let home = temp_home("install-posix");
    let (env, _core) = install_env(&home);
    let extra: Vec<(&str, &str)> = env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let out = run_with_home(&home, &["install", "redvig"], &extra);
    assert!(out.status.success(), "install redvig should exit 0: {out:?}");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("Launcher: "), "{stderr}");
    assert!(stderr.contains("MCP command: "), "{stderr}");
    let launcher = home.join(".redvig/bin/redvig");
    assert!(launcher.is_file(), "the launcher should exist");
    let content = std::fs::read_to_string(&launcher).unwrap();
    assert!(content.contains("# redvig launcher version: "), "{content}");
    assert!(content.contains("REDVIG_MODULES='redvig'"), "{content}");
    assert!(content.contains("REDVIG_MODULE_REDVIG='"), "{content}");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&launcher).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o755, "launcher must be 0755");
    }
    // Idempotent: a second run changes nothing.
    let out = run_with_home(&home, &["install", "redvig"], &extra);
    assert!(out.status.success());
    let after = std::fs::read_to_string(&launcher).unwrap();
    assert_eq!(content, after, "the launcher must not change on a second run");
    std::fs::remove_dir_all(&home).ok();
}

#[cfg(unix)]
#[test]
fn install_redvig_rejects_a_missing_module_without_writing_anything() {
    let home = temp_home("install-missing");
    let extra: Vec<(&str, &str)> = vec![
        ("REDVIG_MODULES", "redvig"),
        ("REDVIG_MODULE_REDVIG", "/no-such-dir/redvig"),
    ];
    let out = run_with_home(&home, &["install", "redvig"], &extra);
    assert_eq!(out.status.code(), Some(1));
    assert!(!home.join(".redvig/bin").exists(), "nothing written before the failure");
    std::fs::remove_dir_all(&home).ok();
}

#[cfg(unix)]
#[test]
fn install_redvig_writes_empty_modules_is_a_failure() {
    let home = temp_home("install-empty");
    let extra: Vec<(&str, &str)> = vec![("REDVIG_MODULES", "")];
    let out = run_with_home(&home, &["install", "redvig"], &extra);
    assert_eq!(out.status.code(), Some(1));
    std::fs::remove_dir_all(&home).ok();
}

// ---------------------------------------------------------------------
// mcp
// ---------------------------------------------------------------------

#[test]
fn mcp_answers_initialize_and_ping_on_stdout() {
    let mut child = Command::new(binary_path())
        .arg("mcp")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("failed to spawn mcp");
    {
        use std::io::Write;
        let stdin = child.stdin.as_mut().expect("stdin");
        writeln!(stdin, "{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{{}}}}").unwrap();
        writeln!(stdin, "{{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"ping\"}}").unwrap();
    }
    let output = child.wait_with_output().expect("wait failed");
    assert!(output.status.success(), "mcp must exit 0: {output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let frames: Vec<&str> = stdout.lines().collect();
    assert_eq!(frames.len(), 2, "{stdout}");
    let init: serde_json::Value = serde_json::from_str(frames[0]).unwrap();
    assert_eq!(init["result"]["protocolVersion"], "2025-11-25");
    assert_eq!(init["result"]["serverInfo"]["name"], "redvig");
    let ping: serde_json::Value = serde_json::from_str(frames[1]).unwrap();
    assert_eq!(ping["result"], serde_json::json!({}));
}

#[test]
fn mcp_unknown_method_errors_and_continues() {
    let mut child = Command::new(binary_path())
        .arg("mcp")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("failed to spawn mcp");
    {
        use std::io::Write;
        let stdin = child.stdin.as_mut().expect("stdin");
        writeln!(stdin, "{{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"resources/list\"}}").unwrap();
        writeln!(stdin, "{{\"jsonrpc\":\"2.0\",\"id\":4,\"method\":\"ping\"}}").unwrap();
    }
    let output = child.wait_with_output().expect("wait failed");
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let frames: Vec<&str> = stdout.lines().collect();
    assert_eq!(frames.len(), 2, "{stdout}");
    let err: serde_json::Value = serde_json::from_str(frames[0]).unwrap();
    assert_eq!(err["error"]["code"], -32601);
    let ping: serde_json::Value = serde_json::from_str(frames[1]).unwrap();
    assert_eq!(ping["result"], serde_json::json!({}));
}

#[test]
fn mcp_with_args_is_a_usage_error() {
    let out = run(&["mcp", "extra"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("unknown argument"), "{stderr}");
}

#[test]
fn version_and_help_never_leak_to_stdout_on_error_paths() {
    let out = run(&["--version", "extra"]);
    assert!(out.stdout.is_empty());
    assert_eq!(out.status.code(), Some(2));
}
#[cfg(windows)]
mod windows_tests {
    use super::*;

    #[test]
    fn cmd_launcher_is_ascii_crlf_and_idempotent() {
        let home = temp_home("cmd-launcher");
        let binaries = home.join("binaries/redvig-windows-x86_64-0.1.0-abcdef123456");
        std::fs::create_dir_all(&binaries).unwrap();
        let core = binaries.join("redvig.exe");
        std::fs::write(&core, "fake core\n").unwrap();
        let extra = [
            ("REDVIG_MODULES", "redvig"),
            ("REDVIG_MODULE_REDVIG", core.to_str().unwrap()),
        ];
        let out = run_with_home(&home, &["install", "redvig"], &extra);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "install failed: {out:?}\n{stderr}");
        let launcher = home.join(".redvig/bin/redvig.cmd");
        assert!(launcher.is_file(), "launcher must be written");
        let raw = std::fs::read(&launcher).unwrap();
        assert!(raw.iter().all(|b| *b < 0x80), "launcher must be pure ASCII");
        assert!(String::from_utf8_lossy(&raw).contains("\r\n"), "launcher must be CRLF");
        let content = String::from_utf8(raw).unwrap();
        assert!(content.contains("rem redvig launcher version: "), "{content}");
        assert!(content.contains("set \"REDVIG_MODULE_REDVIG=%~dp0.."), "{content}");
        assert!(content.contains("\"%REDVIG_MODULE_REDVIG%\" %*"), "{content}");

        // Idempotent: a second run leaves the file untouched.
        let before = content.clone();
        let out2 = run_with_home(&home, &["install", "redvig"], &extra);
        assert!(out2.status.success(), "second install failed: {out2:?}");
        let after = String::from_utf8_lossy(&std::fs::read(&launcher).unwrap()).to_string();
        assert_eq!(before, after, "run twice must not change the file");

        std::fs::remove_dir_all(&home).ok();
    }

    /// CI-only: run the real PowerShell registry snippet. Skipped elsewhere.
    #[test]
    fn real_registry_path_registration_on_ci() {
        if std::env::var("REDVIG_CI_REAL_REGISTRY").ok().as_deref() != Some("1") {
            return; // skipped everywhere except the CI Windows runner
        }
        // Read the user PATH before the install.
        let out = std::process::Command::new("powershell")
            .arg("-NoProfile")
            .arg("-NonInteractive")
            .arg("-Command")
            .arg("[Environment]::GetEnvironmentVariable('Path','User')")
            .output()
            .expect("powershell failed");
        let before = String::from_utf8_lossy(&out.stdout).to_string();

        let home = temp_home("real-registry");
        let binaries = home.join("binaries/redvig-windows-x86_64-0.1.0-abcdef123456");
        std::fs::create_dir_all(&binaries).unwrap();
        let core = binaries.join("redvig.exe");
        std::fs::write(&core, "fake core\n").unwrap();
        let extra = [
            ("REDVIG_MODULES", "redvig"),
            ("REDVIG_MODULE_REDVIG", core.to_str().unwrap()),
            // Do NOT set REDVIG_NO_PATH_REGISTRATION: this test exercises the real snippet.
        ];
        let mut cmd = Command::new(binary_path());
        cmd.args(["install", "redvig"])
            .env_clear()
            .env("HOME", home.to_string_lossy().to_string())
            .env("USERPROFILE", home.to_string_lossy().to_string())
            .env("PATH", "C:\\Windows"); // keep it empty-ish
        for (k, v) in &extra {
            cmd.env(k, v);
        }
        cmd.env_remove("REDVIG_NO_PATH_REGISTRATION");
        let out = cmd.output().expect("install failed to run");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "install failed: {out:?}\n{stderr}");

        // The temp bin dir must now appear in the user PATH.
        let out = std::process::Command::new("powershell")
            .arg("-NoProfile")
            .arg("-NonInteractive")
            .arg("-Command")
            .arg("[Environment]::GetEnvironmentVariable('Path','User')")
            .output()
            .expect("powershell failed");
        let after = String::from_utf8_lossy(&out.stdout).to_string();
        let bin_dir = home.join(".redvig").join("bin").to_string_lossy().to_string();
        assert!(
            after.to_lowercase().contains(&bin_dir.to_lowercase()),
            "the temp bin dir must be registered on the user PATH:\n{after}"
        );

        // Restore the original value.
        let mut cmd = Command::new("powershell");
        cmd.arg("-NoProfile")
            .arg("-NonInteractive")
            .arg("-Command")
            .arg(format!(
                "[Environment]::SetEnvironmentVariable('Path', '{}', 'User')",
                before.trim_end_matches('\r').replace('\'', "''")
            ))
            .output()
            .expect("restore failed");

        std::fs::remove_dir_all(&home).ok();
    }
}
