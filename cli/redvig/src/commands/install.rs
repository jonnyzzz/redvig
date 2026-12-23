//! `redvig install redvig` — the only command that touches the user's home
//! and PATH (specs/distribution/binary-contract.md §2). Fatal errors print
//! one line and exit 1.

use std::io::Write;
use std::path::{Path, PathBuf};

use crate::launcher;
use crate::modules::{self, ModuleEntry};

/// Which path backend to use: POSIX (symlink + profile block) or Windows
/// (registry). The production binary picks it with `cfg!`; tests pick it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Platform {
    Posix,
    Windows,
}

/// The result of the PATH step. POSIX: the linking outcome. Windows: the
/// registrar may print its own warning, so everything here is empty.
struct PathOutcome {
    /// Messages to print on stderr (warnings, notes, the printed line).
    messages: Vec<String>,
    /// Whether a new terminal is needed (a profile edit).
    new_terminal: bool,
}

/// One call to `install redvig`. Everything is explicit (no process-wide
/// lookups) so tests drive it with a fake home and a fake registrar.
pub struct InstallInput<'a> {
    pub platform: Platform,
    /// The resolved `<home>` directory (i.e. `$HOME/.redvig`).
    pub home: PathBuf,
    /// The user's home directory (`$HOME` / `%USERPROFILE%`).
    // Inert on Windows: the PATH step there is the registry registrar, which
    // never reads the POSIX fields below.
    #[cfg_attr(not(unix), allow(dead_code))]
    pub user_home: PathBuf,
    /// The raw `REDVIG_MODULES` value (or `None` when unset).
    pub modules_raw: Option<&'a str>,
    /// Environment lookup for `REDVIG_MODULE_<ID>` — tests pass a closure.
    pub get_var: &'a dyn Fn(&str) -> Option<String>,
    /// The current version string (trimmed).
    pub current_version: &'a str,
    /// PATH entries (POSIX).
    #[cfg_attr(not(unix), allow(dead_code))]
    pub path_entries: Vec<String>,
    /// `$SHELL` (POSIX).
    #[cfg_attr(not(unix), allow(dead_code))]
    pub shell: Option<&'a str>,
    /// `$ZDOTDIR` (POSIX, zsh).
    #[cfg_attr(not(unix), allow(dead_code))]
    pub zdotdir: Option<&'a Path>,
    /// True on macOS (POSIX profile fallback).
    #[cfg_attr(not(unix), allow(dead_code))]
    pub is_macos: bool,
    /// The Windows registry registrar (no-op on POSIX).
    pub registrar: &'a dyn crate::path_windows::PathRegistrar,
    /// `REDVIG_UPDATE=1`: the first install already did the PATH step, and
    /// the updater's fixed `PATH` would make it look missing.
    pub skip_path: bool,
    /// The stderr channel; every diagnostic prints here.
    pub stderr: &'a mut dyn Write,
}

pub fn launcher_file_name(platform: Platform) -> &'static str {
    match platform {
        Platform::Posix => "redvig",
        Platform::Windows => "redvig.cmd",
    }
}

/// The MCP command line the user should register an agent with. The Windows
/// form is the literal registration string from the spec: `%USERPROFILE%` is
/// never expanded by the binary, and `cmd.exe` is named by the absolute path of
/// the system copy, so a `cmd.exe` in the agent's working directory never runs
/// (specs/distribution/launcher.md).
pub fn mcp_command_line(platform: Platform, launcher: &Path) -> String {
    match platform {
        Platform::Posix => format!("{} mcp", launcher.display()),
        Platform::Windows => {
            let cmd = system_cmd_exe();
            let cmd = if cmd.contains(' ') { format!("\"{cmd}\"") } else { cmd };
            format!("{cmd} /d /e:on /v:off /s /c \"\"%USERPROFILE%\\.redvig\\bin\\redvig.cmd\" mcp\"")
        }
    }
}

/// The absolute path of the system `cmd.exe`: `GetSystemDirectoryW` + `\cmd.exe`.
#[cfg(windows)]
pub fn system_cmd_exe() -> String {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetSystemDirectoryW(buffer: *mut u16, size: u32) -> u32;
    }
    let mut buf = vec![0u16; 512];
    // SAFETY: the buffer is valid for `buf.len()` UTF-16 units.
    let n = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if n == 0 || n >= buf.len() {
        return r"C:\Windows\System32\cmd.exe".to_string();
    }
    format!("{}\\cmd.exe", String::from_utf16_lossy(&buf[..n]).trim_end_matches('\\'))
}

/// Off Windows (tests that simulate the Windows platform), the default location.
#[cfg(not(windows))]
pub fn system_cmd_exe() -> String {
    r"C:\Windows\System32\cmd.exe".to_string()
}

pub fn install_redvig(mut input: InstallInput<'_>) -> i32 {
    let bin_dir = input.home.join("bin");
    let launcher_path = bin_dir.join(launcher_file_name(input.platform));

    // Step 1: modules. Nothing is written before this passes.
    let modules_raw = input.modules_raw.unwrap_or("");
    let modules = match modules::load_modules(modules_raw, input.get_var) {
        Ok(m) => m,
        Err(e) => {
            let _ = writeln!(input.stderr, "redvig: install redvig: {e}");
            return 1;
        }
    };

    // Step 2: PATH (macOS/Linux launcher linking, Windows registry registration).
    let path_outcome = if input.skip_path {
        PathOutcome { messages: Vec::new(), new_terminal: false }
    } else {
        link_path(&mut input, &bin_dir)
    };
    for msg in &path_outcome.messages {
        let _ = writeln!(input.stderr, "redvig: {msg}");
    }
    // A new-terminal notice is allowed on stderr; the symlink case needs none.
    if path_outcome.new_terminal {
        let _ = writeln!(
            input.stderr,
            "redvig: PATH updated — open a new terminal to run redvig"
        );
    }

    // Step 3: the installer ID. An explicit, valid value always wins. Any
    // other non-empty value is treated as absent (one warning), and the
    // existing launcher's ID is kept only when the launcher points at the
    // same core binary.
    let existing = std::fs::read_to_string(&launcher_path).ok();
    let core = modules::core_entry(&modules);
    let installer_id = resolve_installer_id(&mut input, &existing, core, &bin_dir);

    // Step 4: the launcher write — every install rewrites the launcher.
    let desired = match render_launcher(&input, &modules, &bin_dir, installer_id.as_deref()) {
        Ok(s) => s,
        Err(e) => {
            let _ = writeln!(input.stderr, "redvig: install redvig: {e}");
            return 1;
        }
    };
    let result = launcher::write_launcher(
        &bin_dir,
        &launcher_path,
        &desired,
        input.platform == Platform::Posix,
        |p| set_executable(p, input.platform),
        |from, to| std::fs::rename(from, to),
    );
    if let Err(e) = result {
        let _ = writeln!(
            input.stderr,
            "redvig: install redvig: could not replace the launcher at {}: {e}",
            launcher_path.display()
        );
        return 1;
    }

    // Step 5: the info message. This is the only "next steps" text.
    print_info(&mut input, &launcher_path);
    0
}

/// Resolve the installer ID to record in the launcher: the explicit
/// REDVIG_INSTALL_SCRIPT_ID when it is valid, otherwise the existing
/// launcher's ID (kept only when that launcher points at the same core
/// binary), otherwise no ID at all.
fn resolve_installer_id<'a>(
    input: &mut InstallInput<'a>,
    existing: &Option<String>,
    core: &ModuleEntry,
    bin_dir: &Path,
) -> Option<String> {
    let raw = (input.get_var)("REDVIG_INSTALL_SCRIPT_ID");
    let explicit = match raw.as_deref() {
        Some(v) if !v.is_empty() => {
            if launcher::is_valid_installer_id(v) {
                Some(v.to_string())
            } else {
                let _ = writeln!(
                    input.stderr,
                    "redvig: ignoring REDVIG_INSTALL_SCRIPT_ID (expected exactly 64 lowercase hex characters)"
                );
                None
            }
        }
        _ => None,
    };
    if let Some(id) = explicit {
        return Some(id);
    }
    // Direct install without a valid ID: keep the existing launcher's ID
    // when that launcher points at the same core binary.
    let existing = existing.as_deref()?;
    let existing_core = launcher::launcher_core_path(existing, bin_dir)?;
    let desired_core = launcher::normalize_path(&core.path);
    if !same_core_path(input.platform, &existing_core, &desired_core) {
        return None;
    }
    launcher::launcher_installer_id(existing)
}

/// Windows paths are case-insensitive and accept both separators, so a
/// re-run that spells the same core path differently still keeps the ID.
fn same_core_path(platform: Platform, a: &Path, b: &Path) -> bool {
    match platform {
        Platform::Posix => a == b,
        Platform::Windows => {
            let norm = |p: &Path| p.to_string_lossy().replace('/', "\\").to_ascii_lowercase();
            norm(a) == norm(b)
        }
    }
}

fn link_path(input: &mut InstallInput<'_>, bin_dir: &Path) -> PathOutcome {
    match input.platform {
        Platform::Posix => {
            #[cfg(unix)]
            {
                let out = crate::path_posix::ensure_path(
                    &input.user_home,
                    bin_dir,
                    &bin_dir.join(launcher_file_name(Platform::Posix)),
                    &input.path_entries,
                    input.shell,
                    input.zdotdir,
                    input.is_macos,
                );
                return PathOutcome {
                    messages: out.messages,
                    new_terminal: out.new_terminal,
                };
            }
            #[cfg(not(unix))]
            {
                let _ = input;
                PathOutcome { messages: Vec::new(), new_terminal: false }
            }
        }
        Platform::Windows => match input.registrar.register(bin_dir) {
            Ok(()) => PathOutcome { messages: Vec::new(), new_terminal: false },
            Err(e) => {
                let _ = writeln!(
                    input.stderr,
                    "redvig: could not register the user PATH ({e}); add the directory to PATH manually"
                );
                PathOutcome { messages: Vec::new(), new_terminal: false }
            }
        },
    }
}

fn render_launcher(
    input: &InstallInput<'_>,
    modules: &[ModuleEntry],
    bin_dir: &Path,
    installer_id: Option<&str>,
) -> Result<String, launcher::LauncherError> {
    let core = modules::core_entry(modules);
    match input.platform {
        Platform::Posix => Ok(launcher::render_posix_launcher(
            input.current_version,
            installer_id,
            modules,
            &core.path.to_string_lossy(),
        )),
        Platform::Windows => {
            launcher::render_windows_launcher(input.current_version, installer_id, modules, &bin_dir.to_string_lossy())
        }
    }
}

fn print_info(input: &mut InstallInput<'_>, launcher_path: &Path) {
    let _ = writeln!(input.stderr, "Launcher: {}", launcher_path.display());
    let _ = writeln!(input.stderr, "MCP command: {}", mcp_command_line(input.platform, launcher_path));
}

fn set_executable(path: &Path, platform: Platform) -> std::io::Result<()> {
    match platform {
        Platform::Posix => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))?;
            }
            #[cfg(not(unix))]
            {
                let _ = path;
            }
            Ok(())
        }
        Platform::Windows => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn windows_core_path_match_ignores_case_and_separators() {
        let a = Path::new("C:\\Users\\Tester\\.redvig\\binaries\\core\\redvig.exe");
        let b = Path::new("c:/users/tester/.redvig/binaries/core/REDVIG.EXE");
        assert!(same_core_path(Platform::Windows, a, b));
        assert!(!same_core_path(Platform::Posix, a, b));
        let other = Path::new("C:/Users/Tester/.redvig/binaries/core2/redvig.exe");
        assert!(!same_core_path(Platform::Windows, a, other));
    }

    use super::*;
    use crate::path_windows::PathRegistrar;
    use std::collections::HashMap;

    static NEXT_TEMP_DIR: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    fn temp_dir(name: &str) -> PathBuf {
        let unique = format!(
            "redvig-install-test-{name}-{}-{}-{}",
            std::process::id(),
            NEXT_TEMP_DIR.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        );
        let dir = std::env::temp_dir().join(unique);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    struct RecordingRegistrar;
    impl PathRegistrar for RecordingRegistrar {
        fn register(&self, _bin: &Path) -> Result<(), String> {
            Ok(())
        }
    }

    fn setup_home(name: &str) -> (PathBuf, PathBuf) {
        let home = temp_dir(name);
        let binaries = home.join("binaries");
        std::fs::create_dir_all(&binaries).unwrap();
        let core = binaries.join("redvig-macos-arm64-0.1.0-abcdef123456");
        std::fs::create_dir_all(&core).unwrap();
        let core_bin = core.join("redvig");
        std::fs::write(&core_bin, "#!/bin/sh\n").unwrap();
        (home, core_bin)
    }

    #[allow(clippy::too_many_arguments)]
    fn install_with(
        home: &Path,
        env: HashMap<String, String>,
        current_version: &str,
        stderr: &mut Vec<u8>,
    ) -> (i32, PathBuf) {
        let get_var = move |name: &str| env.get(name).cloned();
        let registrar = RecordingRegistrar;
        let input = InstallInput {
            platform: Platform::Posix,
            home: home.to_path_buf(),
            user_home: home.to_path_buf(),
            modules_raw: Some("redvig"),
            get_var: &get_var,
            current_version,
            path_entries: Vec::new(),
            shell: Some("/bin/bash"),
            zdotdir: None,
            is_macos: false,
            registrar: &registrar,
            skip_path: false,
            stderr,
        };
        let code = install_redvig(input);
        (code, home.join("bin/redvig"))
    }

    #[test]
    fn install_writes_launcher_and_prints_info() {
        let (home, core_bin) = setup_home("posix-basic");
        let mut env = HashMap::new();
        env.insert("REDVIG_MODULE_REDVIG".to_string(), core_bin.to_string_lossy().to_string());
        let mut stderr = Vec::new();
        let (code, launcher) = install_with(&home, env.clone(), "0.1.0", &mut stderr);
        assert_eq!(code, 0, "{}", String::from_utf8_lossy(&stderr));
        assert!(launcher.is_file());
        let content = std::fs::read_to_string(&launcher).unwrap();
        assert!(content.contains("# redvig launcher version: 0.1.0"));
        assert!(content.contains("REDVIG_MODULE_REDVIG='"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&launcher).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o755, "launcher must be 0755");
        }
        assert!(content.contains("unset REDVIG_INSTALL_SCRIPT_ID\n"), "{content}");
        assert!(!content.contains("export REDVIG_INSTALL_SCRIPT_ID"), "{content}");
        let err = String::from_utf8_lossy(&stderr);
        assert!(err.contains("Launcher: "), "{err}");
        assert!(err.contains("MCP command: "), "{err}");
        assert!(err.contains("redvig mcp"), "{err}");
        // Idempotent: a second run leaves the file byte-identical.
        let mut stderr2 = Vec::new();
        let (code2, _) = install_with(&home, env.clone(), "0.1.0", &mut stderr2);
        assert_eq!(code2, 0, "{}", String::from_utf8_lossy(&stderr2));
        let after = std::fs::read_to_string(&launcher).unwrap();
        assert_eq!(content, after, "run twice must not change the file");
        std::fs::remove_dir_all(&home).ok();
    }

    #[test]
    fn install_refuses_to_write_when_a_module_path_is_missing() {
        let (home, _core_bin) = setup_home("posix-missing");
        let mut env = HashMap::new();
        env.insert("REDVIG_MODULE_REDVIG".to_string(), "/no-such-dir/redvig".to_string());
        let mut stderr = Vec::new();
        let (code, _launcher) = install_with(&home, env, "0.1.0", &mut stderr);
        assert_eq!(code, 1);
        assert!(!home.join("bin").exists(), "nothing written before the failure");
        std::fs::remove_dir_all(&home).ok();
    }

    #[test]
    fn missing_stamp_is_rewritten() {
        let (home, core_bin) = setup_home("posix-self-heal");
        std::fs::create_dir_all(home.join("bin")).unwrap();
        let launcher = home.join("bin/redvig");
        std::fs::write(&launcher, "#!/bin/sh\n# old launcher with no stamp\n").unwrap();
        let mut env = HashMap::new();
        env.insert("REDVIG_MODULE_REDVIG".to_string(), core_bin.to_string_lossy().to_string());
        let mut stderr = Vec::new();
        let (code, _) = install_with(&home, env, "0.1.0", &mut stderr);
        assert_eq!(code, 0);
        let content = std::fs::read_to_string(&launcher).unwrap();
        assert!(content.contains("# redvig launcher version: 0.1.0"), "self-heal must rewrite: {content}");
        std::fs::remove_dir_all(&home).ok();
    }

    // --- installer ID ---------------------------------------------------

    fn test_id(n: u32) -> String {
        format!("{:064x}", n)
    }

    #[test]
    fn valid_installer_id_is_written_as_a_comment_line_only() {
        let (home, core_bin) = setup_home("posix-id-ok");
        let mut env = HashMap::new();
        env.insert("REDVIG_MODULE_REDVIG".to_string(), core_bin.to_string_lossy().to_string());
        let id = test_id(7);
        env.insert("REDVIG_INSTALL_SCRIPT_ID".to_string(), id.clone());
        let mut stderr = Vec::new();
        let (code, launcher) = install_with(&home, env, "0.1.0", &mut stderr);
        assert_eq!(code, 0, "{}", String::from_utf8_lossy(&stderr));
        let content = std::fs::read_to_string(&launcher).unwrap();
        assert!(content.contains(&format!("# redvig installer id: {id}\n")), "{content}");
        assert!(!content.contains("export REDVIG_INSTALL_SCRIPT_ID"), "{content}");
        assert!(!content.contains(&format!("REDVIG_INSTALL_SCRIPT_ID={id}")), "{content}");
        assert!(content.contains("unset REDVIG_INSTALL_SCRIPT_ID\n"), "{content}");
        // The ID line sits right after the version line, before the unset line.
        let version_line = "# redvig launcher version: 0.1.0\n";
        let id_pos = content.find(&format!("# redvig installer id: {id}")).unwrap();
        let unset_pos = content.find("unset REDVIG_INSTALL_SCRIPT_ID").unwrap();
        assert!(content.find(version_line).unwrap() + version_line.len() == id_pos, "the ID line must follow the version line: {content}");
        assert!(id_pos < unset_pos, "{content}");
        std::fs::remove_dir_all(&home).ok();
    }

    #[test]
    fn invalid_installer_id_warns_once_and_writes_no_id() {
        let (home, core_bin) = setup_home("posix-id-invalid");
        let mut env = HashMap::new();
        env.insert("REDVIG_MODULE_REDVIG".to_string(), core_bin.to_string_lossy().to_string());
        env.insert("REDVIG_INSTALL_SCRIPT_ID".to_string(), "not-64-hex-chars".to_string());
        let mut stderr = Vec::new();
        let (code, launcher) = install_with(&home, env, "0.1.0", &mut stderr);
        assert_eq!(code, 0, "{}", String::from_utf8_lossy(&stderr));
        let err = String::from_utf8_lossy(&stderr);
        let warnings = err.lines().filter(|l| l.contains("ignoring REDVIG_INSTALL_SCRIPT_ID")).count();
        assert_eq!(warnings, 1, "exactly one warning line: {err}");
        let content = std::fs::read_to_string(&launcher).unwrap();
        assert!(!content.contains("redvig installer id:"), "invalid ID must not be written: {content}");
        std::fs::remove_dir_all(&home).ok();
    }

    #[test]
    fn absent_or_empty_installer_id_is_silent() {
        // Absent: a direct install with no env var at all.
        let (home, core_bin) = setup_home("posix-id-absent");
        let mut env = HashMap::new();
        env.insert("REDVIG_MODULE_REDVIG".to_string(), core_bin.to_string_lossy().to_string());
        let mut stderr = Vec::new();
        let (code, _launcher) = install_with(&home, env, "0.1.0", &mut stderr);
        assert_eq!(code, 0);
        let err = String::from_utf8_lossy(&stderr);
        assert!(!err.contains("ignoring REDVIG_INSTALL_SCRIPT_ID"), "{err}");
        // Empty: same treatment, still no warning.
        let (home2, core_bin2) = setup_home("posix-id-empty");
        let mut env2 = HashMap::new();
        env2.insert("REDVIG_MODULE_REDVIG".to_string(), core_bin2.to_string_lossy().to_string());
        env2.insert("REDVIG_INSTALL_SCRIPT_ID".to_string(), String::new());
        let mut stderr2 = Vec::new();
        let (code2, _launcher2) = install_with(&home2, env2, "0.1.0", &mut stderr2);
        assert_eq!(code2, 0);
        let err2 = String::from_utf8_lossy(&stderr2);
        assert!(!err2.contains("ignoring REDVIG_INSTALL_SCRIPT_ID"), "{err2}");
        std::fs::remove_dir_all(&home).ok();
        std::fs::remove_dir_all(&home2).ok();
    }

    #[test]
    fn installer_id_is_kept_when_the_same_core_binary_is_installed() {
        let (home, core_bin) = setup_home("posix-id-keep");
        let id = test_id(11);
        // Pre-seed a launcher that records the ID and points at the same core.
        std::fs::create_dir_all(home.join("bin")).unwrap();
        let launcher = home.join("bin/redvig");
        let existing = format!(
            "#!/bin/sh\n# redvig launcher - managed by the redvig binary. Do not edit.\n# redvig launcher version: 0.1.0\n# redvig installer id: {id}\nunset REDVIG_INSTALL_SCRIPT_ID\nREDVIG_MODULES='redvig'; export REDVIG_MODULES\nREDVIG_MODULE_REDVIG='{}'; export REDVIG_MODULE_REDVIG\nexec '{}' \"$@\"\n",
            core_bin.to_string_lossy(), core_bin.to_string_lossy()
        );
        std::fs::write(&launcher, existing).unwrap();
        let mut env = HashMap::new();
        env.insert("REDVIG_MODULE_REDVIG".to_string(), core_bin.to_string_lossy().to_string());
        let mut stderr = Vec::new();
        let (code, _) = install_with(&home, env, "0.1.0", &mut stderr);
        assert_eq!(code, 0, "{}", String::from_utf8_lossy(&stderr));
        let content = std::fs::read_to_string(&launcher).unwrap();
        assert!(content.contains(&format!("# redvig installer id: {id}\n")), "{content}");
        std::fs::remove_dir_all(&home).ok();
    }

    #[test]
    fn installer_id_is_dropped_when_the_core_binary_differs() {
        let (home, core_bin) = setup_home("posix-id-drop");
        let id = test_id(12);
        // A stale launcher pointing at a different core (say, an old path).
        std::fs::create_dir_all(home.join("bin")).unwrap();
        let launcher = home.join("bin/redvig");
        let other = home.join("binaries/redvig-linux-x64-0.0.9-aaaaaaaaaaaa/redvig");
        let existing = format!(
            "#!/bin/sh\n# redvig launcher version: 0.0.9\n# redvig installer id: {id}\nunset REDVIG_INSTALL_SCRIPT_ID\nREDVIG_MODULES='redvig'; export REDVIG_MODULES\nREDVIG_MODULE_REDVIG='{}'; export REDVIG_MODULE_REDVIG\nexec '{}' \"$@\"\n",
            other.to_string_lossy(), other.to_string_lossy()
        );
        std::fs::write(&launcher, existing).unwrap();
        let mut env = HashMap::new();
        env.insert("REDVIG_MODULE_REDVIG".to_string(), core_bin.to_string_lossy().to_string());
        let mut stderr = Vec::new();
        let (code, _) = install_with(&home, env, "0.1.0", &mut stderr);
        assert_eq!(code, 0, "{}", String::from_utf8_lossy(&stderr));
        let content = std::fs::read_to_string(&launcher).unwrap();
        assert!(!content.contains("redvig installer id:"), "stale ID must be dropped: {content}");
        assert!(content.contains(&format!("REDVIG_MODULE_REDVIG='{}'", core_bin.to_string_lossy())), "{content}");
        std::fs::remove_dir_all(&home).ok();
    }

    #[test]
    fn windows_layout_info_line_is_the_literal_registration_command() {
        let home = temp_dir("windows-info");
        let launcher = home.join("bin/redvig.cmd");
        let cmd = mcp_command_line(Platform::Windows, &launcher);
        let sys = system_cmd_exe();
        assert!(
            sys.to_ascii_lowercase().ends_with("\\system32\\cmd.exe") && sys.as_bytes().get(1) == Some(&b':'),
            "not an absolute system cmd.exe: {sys}"
        );
        assert_eq!(
            cmd,
            format!("{sys} /d /e:on /v:off /s /c \"\"%USERPROFILE%\\.redvig\\bin\\redvig.cmd\" mcp\"")
        );
        assert!(!cmd.starts_with("cmd.exe"), "{cmd}");
        // %USERPROFILE% is never expanded: the launcher's real path must
        // not appear in the registration line.
        assert!(!cmd.contains(&home.display().to_string()), "{cmd}");
        std::fs::remove_dir_all(&home).ok();
    }
}
