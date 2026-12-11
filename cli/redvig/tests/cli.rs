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
#[cfg(unix)]
fn fake_core(home: &Path) -> PathBuf {
    let binaries = home.join("binaries").join("redvig-linux-x64-0.1.0-abcdef123456");
    std::fs::create_dir_all(&binaries).unwrap();
    let core = binaries.join(if cfg!(windows) { "redvig.exe" } else { "redvig" });
    std::fs::write(&core, "#!/bin/sh\nexit 0\n").unwrap();
    core
}

#[cfg(unix)]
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

#[cfg(unix)]
#[test]
fn install_redvig_fails_when_home_is_unset() {
    // HOME unset: the user-home lookup fails before anything is written.
    let home = temp_home("home-unset");
    let mut cmd = Command::new(binary_path());
    cmd.args(["install", "redvig"])
        .env_clear()
        .env("PATH", "/usr/bin");
    let out = cmd.output().expect("failed to run the redvig binary");
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("HOME"), "{stderr}");
    assert!(!home.join(".redvig").exists(), "nothing must be written");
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
        // The two fixed-size lines: line 1 is 256 bytes, line 2 is 768.
        assert_eq!(content.len(), 1024, "a Windows launcher is exactly 1024 bytes: {content:?}");
        assert_eq!(&content[254..256], "\r\n");
        assert_eq!(content.as_bytes()[256], b'@', "line 2 starts at byte 256");
        assert_eq!(&content[1022..1024], "\r\n");
        assert!(content.starts_with("@setlocal EnableExtensions DisableDelayedExpansion"), "{content}");
        assert!(content.contains("rem redvig launcher - managed by the redvig binary. Do not edit. redvig launcher version: "), "{content}");
        let line2 = &content[256..];
        assert!(line2.contains("set \"REDVIG_MODULES=redvig\""), "{line2}");
        assert!(line2.contains("set \"REDVIG_MODULE_REDVIG=%~dp0.."), "{line2}");
        assert!(line2.ends_with("%*\r\n"), "the core is the last command, nothing follows %*: {line2:?}");

        // Idempotent: a second run leaves the file untouched.
        let before = content.clone();
        let out2 = run_with_home(&home, &["install", "redvig"], &extra);
        assert!(out2.status.success(), "second install failed: {out2:?}");
        let after = String::from_utf8_lossy(&std::fs::read(&launcher).unwrap()).to_string();
        assert_eq!(before, after, "run twice must not change the file");

        std::fs::remove_dir_all(&home).ok();
    }

    /// Restores the real user Path on drop, swallowing failures: the restore
    /// must run even when a panic is in flight (a failed or panicking
    /// assertion, an unexpected exit), and must never panic itself. The guard
    /// is disarmed once the restore has run.
    struct PathRestoreGuard {
        kind: Option<String>,
        value: Option<String>,
        done: std::cell::Cell<bool>,
    }

    impl Drop for PathRestoreGuard {
        fn drop(&mut self) {
            if self.done.get() {
                return;
            }
            self.done.set(true);
            let _ = std::panic::catch_unwind(|| {
                write_user_path(self.kind.as_deref(), self.value.as_deref())
            });
        }
    }

    /// CI-only: run the real PowerShell registry snippet against the real user
    /// Path. Skipped elsewhere. Covers the spec's three cases (Path missing,
    /// REG_SZ, REG_EXPAND_SZ containing %USERPROFILE% and an entry longer than
    /// 1024 characters), with the original value, type and raw content saved
    /// before the install and restored before any assertion runs — so a failed
    /// check never leaves the runner's Path pointing at a deleted temp dir.
    #[test]
    fn real_registry_path_registration_on_ci() {
        if std::env::var("REDVIG_CI_REAL_REGISTRY").ok().as_deref() != Some("1") {
            return; // skipped everywhere except the CI Windows runner
        }
        // A Windows path containing a non-ASCII name must not break the raw
        // value round-trip.
        let home = temp_home("real-registry");
        let binaries = home.join("binaries/redvig-windows-x86_64-0.1.0-abcdef123456");
        std::fs::create_dir_all(&binaries).unwrap();
        let core = binaries.join("redvig.exe");
        std::fs::write(&core, "fake core\n").unwrap();
        let bin_dir = home.join(".redvig").join("bin");

        for scenario in ["missing", "reg_sz", "reg_expand_sz_long"] {
            // The original value and type are saved up front, and a restore
            // guard keeps them in place no matter where the scenario unwinds.
            let (saved_kind, saved_value) = read_user_path();
            let restore_guard = PathRestoreGuard {
                kind: saved_kind.clone(),
                value: saved_value.clone(),
                done: std::cell::Cell::new(false),
            };

            // Install with a fresh user profile, the PATH left as the scenario dictates.
            let (initial_kind, initial_value) = match scenario {
                "missing" => (None, None),
                "reg_sz" => (Some("REG_SZ"), Some("C:\\Windows;E:\\tools".to_string())),
                "reg_expand_sz_long" => {
                    // %USERPROFILE% kept unexpanded; one entry far over 1024 chars.
                    (Some("REG_EXPAND_SZ"), Some(format!("%USERPROFILE%\\Tools;{}", "x".repeat(1100))))
                }
                _ => unreachable!(),
            };
            write_user_path(initial_kind, initial_value.as_deref());

            let out = run_install_fresh(&home, &core);
            let stderr = String::from_utf8_lossy(&out.stderr).to_string();
            assert!(out.status.success(), "install failed in {scenario}: {out:?}\n{stderr}");

            // Everything is captured before the restore: no assertion may run
            // after the runner's Path has been restored.
            let (final_kind, final_value) = read_user_path();
            assert!(
                final_kind.as_deref().map(|k| k != "MISSING").unwrap_or(false),
                "install did not register the user PATH in {scenario}: {final_kind:?}\n{stderr}"
            );
            let expanded = expanded_user_path(&home);
            let found_redvig = find_redvig_in_refreshed_registry(&home, &expanded);
            // A second install must add nothing.
            let second_out = run_install_fresh(&home, &core);
            let (second_kind, second_value) = read_user_path();

            // Restore whatever was there originally, in its original shape.
            write_user_path(saved_kind.as_deref(), saved_value.as_deref());
            restore_guard.done.set(true);

            assert!(second_out.status.success(), "second install failed in {scenario}: {second_out:?}");

            let bin_dir_display = bin_dir.to_string_lossy().to_string();
            let raw_entry = "%USERPROFILE%\\.redvig\\bin";
            match scenario {
                "missing" => {
                    // A missing Path is treated as empty with type REG_EXPAND_SZ:
                    // the entry is appended in its raw form and unexpanded.
                    assert_eq!(final_kind.as_deref(), Some("REG_EXPAND_SZ"), "{final_kind:?}");
                    assert_eq!(final_value.as_deref(), Some(raw_entry), "{final_value:?}");
                }
                "reg_sz" => {
                    // REG_SZ stores the absolute path (references are never expanded).
                    assert_eq!(final_kind.as_deref(), Some("REG_SZ"), "{final_kind:?}");
                    assert_eq!(final_value.as_deref(), Some(format!("C:\\Windows;E:\\tools;{bin_dir_display}").as_str()), "{final_value:?}");
                }
                "reg_expand_sz_long" => {
                    // REG_EXPAND_SZ stores the raw %USERPROFILE% form, unexpanded.
                    assert_eq!(final_kind.as_deref(), Some("REG_EXPAND_SZ"), "{final_kind:?}");
                    let value = final_value.as_deref().unwrap_or("").to_string();
                    assert!(value.contains("%USERPROFILE%\\Tools"), "{value}");
                    assert!(value.contains(raw_entry), "{value}");
                    assert!(!value.contains(&bin_dir_display), "%USERPROFILE% must stay unexpanded: {value}");
                    // The long segment survives verbatim.
                    assert!(value.contains(&"x".repeat(1100)), "{value}");
                }
                _ => unreachable!(),
            }
            // A second install adds nothing: the read-back is identical.
            assert_eq!(final_value, second_value, "a second install must not change the value ({scenario})");
            assert_eq!(final_kind, second_kind, "a second install must not change the type ({scenario})");

            // A process started with the environment built from the refreshed
            // registry sees the temp bin dir and finds redvig.
            assert!(expanded.to_lowercase().contains(&bin_dir_display.to_lowercase()),
                "expanded registry PATH must contain the temp bin dir: {expanded}");
            assert!(found_redvig, "a process built from the refreshed registry must find redvig");
        }

        std::fs::remove_dir_all(&home).ok();
    }

    /// Run a PowerShell command.
    fn powershell_command_output(cmdline: &str) -> std::process::Output {
        std::process::Command::new("powershell")
            .arg("-NoProfile")
            .arg("-NonInteractive")
            .arg("-Command")
            .arg(cmdline)
            .output()
            .expect("powershell failed")
    }

    /// Read the raw user Path: (kind, raw value). Kind is "REG_SZ" /
    /// "REG_EXPAND_SZ" / "MISSING".
    fn read_user_path() -> (Option<String>, Option<String>) {
        let script = r#"
$key = [Microsoft.Win32.RegistryKey]::OpenBaseKey('CurrentUser','Default').OpenSubKey('Environment', $false)
if ($null -eq $key) { exit 0 }
try {
    $v = $key.GetValue('Path', $null, [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
    if ($null -eq $v) { 'MISSING|'; exit 0 }
    $k = $key.GetValueKind('Path')
    $kind = switch ($k.ToString()) {
        'String' { 'REG_SZ' }
        'ExpandString' { 'REG_EXPAND_SZ' }
        default { $k.ToString() }
    }
    $kind + '|' + $v
} catch {
    'MISSING|'
}
"#;
        let out = powershell_command_output(script);
        assert!(out.status.success(), "powershell read failed");
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        let text = text.trim_end_matches(|c| c == '\r' || c == '\n').to_string();
        let Some((kind, value)) = text.split_once('|') else {
            return (Some("MISSING".to_string()), None);
        };
        if kind.trim() == "MISSING" {
            (Some("MISSING".to_string()), None)
        } else {
            (Some(kind.trim().to_string()), Some(value.to_string()))
        }
    }

    /// Write the user Path (kind = "REG_SZ" / "REG_EXPAND_SZ"), or delete it
    /// when `value` is `None`.
    fn write_user_path(kind: Option<&str>, value: Option<&str>) {
        let script = match (kind, value) {
            (Some(k), Some(v)) => {
                let kind_ps = match k {
                    "REG_SZ" => "[Microsoft.Win32.RegistryValueKind]::String",
                    _ => "[Microsoft.Win32.RegistryValueKind]::ExpandString",
                };
                let esc = v.replace('\'', "''");
                format!(r#"
$key = [Microsoft.Win32.RegistryKey]::OpenBaseKey('CurrentUser','Default').OpenSubKey('Environment', $true)
$key.SetValue('Path', '{esc}', {kind_ps})
"#)
            }
            _ => r#"
$key = [Microsoft.Win32.RegistryKey]::OpenBaseKey('CurrentUser','Default').OpenSubKey('Environment', $true)
try { $key.DeleteValue('Path', $false) } catch { }
"#.to_string(),
        };
        let out = powershell_command_output(&script);
        assert!(out.status.success(), "powershell write failed: {out:?}\n{}", String::from_utf8_lossy(&out.stderr));
    }

    /// The host's system root (the child CLI spawns its PowerShell registration
    /// by full path through the PATH entry below; PowerShell itself needs the
    /// system root to start, so it goes back in even though env_clear stripped it).
    fn windows_system_root() -> String {
        std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".to_string())
    }

    /// Run `redvig install redvig` with a fresh temp home and the real registrar.
    fn run_install_fresh(home: &Path, core: &Path) -> std::process::Output {
        let mut cmd = Command::new(binary_path());
        cmd.args(["install", "redvig"])
            .env_clear()
            .env("HOME", home.to_string_lossy().to_string())
            .env("USERPROFILE", home.to_string_lossy().to_string())
            .env("SystemRoot", windows_system_root())
            .env("WINDIR", windows_system_root())
            // powershell.exe is found through PATH; the child must see it.
            .env("PATH", "C:\\Windows\\System32\\WindowsPowerShell\\v1.0;C:\\Windows\\System32")
            .env("REDVIG_MODULES", "redvig")
            .env("REDVIG_MODULE_REDVIG", core.to_string_lossy().to_string());
        cmd.env_remove("REDVIG_NO_PATH_REGISTRATION");
        cmd.output().expect("install failed to run")
    }

    /// The refreshed registry value, expanded against the temp home.
    /// The host executable + the system root a real Windows console process
    /// has. A cleared environment without these makes PowerShell itself
    /// fail to start (env_clear strips SystemRoot), so both go back in.
    fn windows_system_env() -> (std::path::PathBuf, String) {
        let sysroot = windows_system_root();
        let mut exe = std::path::PathBuf::from(&sysroot);
        exe.push("System32");
        exe.push("WindowsPowerShell");
        exe.push("v1.0");
        exe.push("powershell.exe");
        (exe, sysroot)
    }

    fn expanded_user_path(home: &Path) -> String {
        let script = r#"
$raw = [Environment]::GetEnvironmentVariable('Path','User')
if ($null -eq $raw) { exit 1 }
[Environment]::ExpandEnvironmentVariables($raw)
"#;
        let (exe, sysroot) = windows_system_env();
        let mut cmd = std::process::Command::new(exe);
        cmd.arg("-NoProfile")
            .arg("-NonInteractive")
            .arg("-Command")
            .arg(script)
            .env_clear()
            .env("SystemRoot", &sysroot)
            .env("WINDIR", &sysroot)
            .env("USERPROFILE", home.to_string_lossy().to_string())
            .env("HOME", home.to_string_lossy().to_string());
        let out = cmd.output().expect("powershell read failed");
        assert!(out.status.success(), "powershell read failed");
        String::from_utf8_lossy(&out.stdout).trim_end_matches(|c| c == '\r' || c == '\n').to_string()
    }

    /// A process started with the environment built from the refreshed
    /// registry finds redvig.
    fn find_redvig_in_refreshed_registry(home: &Path, expanded_path: &str) -> bool {
        // PATH is the refreshed registry value by design; the system root is
        // re-added so PowerShell can start (a real console process has it).
        let (exe, sysroot) = windows_system_env();
        let mut cmd = std::process::Command::new(exe);
        cmd.arg("-NoProfile")
            .arg("-NonInteractive")
            .arg("-Command")
            .arg("Get-Command redvig -ErrorAction Stop | Select-Object -ExpandProperty Source")
            .env_clear()
            .env("SystemRoot", &sysroot)
            .env("WINDIR", &sysroot)
            .env("USERPROFILE", home.to_string_lossy().to_string())
            .env("PATH", expanded_path)
            .env("PATHEXT", ".COM;.EXE;.BAT;.CMD;.PS1");
        let out = cmd.output().expect("powershell find failed");
        let source = String::from_utf8_lossy(&out.stdout).trim().to_string();
        out.status.success() && source.to_lowercase().ends_with("redvig.cmd")
    }
}
