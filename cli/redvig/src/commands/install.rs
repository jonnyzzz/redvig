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
    /// The stderr channel; every diagnostic prints here.
    pub stderr: &'a mut dyn Write,
}

pub fn launcher_file_name(platform: Platform) -> &'static str {
    match platform {
        Platform::Posix => "redvig",
        Platform::Windows => "redvig.cmd",
    }
}

/// The MCP command line the user should register an agent with.
pub fn mcp_command_line(platform: Platform, launcher: &Path) -> String {
    match platform {
        Platform::Posix => format!("{} mcp", launcher.display()),
        Platform::Windows => format!("cmd.exe /d /s /c \"\"{}\" mcp\"", launcher.display()),
    }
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
    let path_outcome = link_path(&mut input, &bin_dir);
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

    // Step 3: newer-launcher guard — silent and without a "next steps" tail.
    let existing = std::fs::read_to_string(&launcher_path).ok();
    if launcher::keep_launcher(existing.as_deref(), input.current_version) == launcher::KeepLauncher::Keep {
        return 0;
    }

    // Step 4: the launcher write.
    let desired = match render_launcher(&input, &modules, &bin_dir) {
        Ok(s) => s,
        Err(e) => {
            let _ = writeln!(input.stderr, "redvig: install redvig: {e}");
            return 1;
        }
    };
    let content_changed = match &existing {
        Some(existing) => {
            launcher::normalize_launcher(existing) != launcher::normalize_launcher(&desired)
        }
        None => true,
    };
    if content_changed {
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
    } else if input.platform == Platform::Posix && !is_executable(&launcher_path) {
        // An unchanged launcher that lost its executable bit self-heals in place.
        let _ = set_executable(&launcher_path, input.platform);
    }

    // Step 5: the info message. This is the only "next steps" text.
    print_info(&mut input, &launcher_path);
    0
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
) -> Result<String, launcher::LauncherError> {
    let core = modules::core_entry(modules);
    match input.platform {
        Platform::Posix => Ok(launcher::render_posix_launcher(
            input.current_version,
            modules,
            &core.path.to_string_lossy(),
        )),
        Platform::Windows => {
            launcher::render_windows_launcher(input.current_version, modules, &bin_dir.to_string_lossy())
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

fn is_executable(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path)
            .map(|m| m.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        false
    }
}

#[cfg(test)]
mod tests {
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
        let err = String::from_utf8_lossy(&stderr);
        assert!(err.contains("Launcher: "), "{err}");
        assert!(err.contains("MCP command: "), "{err}");
        assert!(err.contains("redvig mcp"), "{err}");
        // Idempotent: a second run does not rewrite anything.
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
    fn newer_launcher_is_kept_silently() {
        let (home, core_bin) = setup_home("posix-guard");
        std::fs::create_dir_all(home.join("bin")).unwrap();
        let launcher = home.join("bin/redvig");
        std::fs::write(&launcher, "# redvig launcher version: 9.9.9\n").unwrap();
        let mut env = HashMap::new();
        env.insert("REDVIG_MODULE_REDVIG".to_string(), core_bin.to_string_lossy().to_string());
        let mut stderr = Vec::new();
        let (code, _) = install_with(&home, env, "0.1.0", &mut stderr);
        assert_eq!(code, 0);
        let content = std::fs::read_to_string(&launcher).unwrap();
        assert_eq!(content, "# redvig launcher version: 9.9.9\n", "newer launcher must be kept");
        // The guard prints nothing: no next-steps tail.
        let err = String::from_utf8_lossy(&stderr);
        assert!(!err.contains("Launcher: "), "{err}");
        assert!(!err.contains("MCP command: "), "{err}");
        std::fs::remove_dir_all(&home).ok();
    }

    #[test]
    fn unparseable_stamp_is_kept_silently() {
        let (home, core_bin) = setup_home("posix-unparseable");
        std::fs::create_dir_all(home.join("bin")).unwrap();
        let launcher = home.join("bin/redvig");
        std::fs::write(&launcher, "# redvig launcher version: 0.1.0-SNAPSHOT\n").unwrap();
        let mut env = HashMap::new();
        env.insert("REDVIG_MODULE_REDVIG".to_string(), core_bin.to_string_lossy().to_string());
        let mut stderr = Vec::new();
        let (code, _) = install_with(&home, env, "0.1.0", &mut stderr);
        assert_eq!(code, 0);
        let content = std::fs::read_to_string(&launcher).unwrap();
        assert_eq!(content, "# redvig launcher version: 0.1.0-SNAPSHOT\n", "unparseable stamp must be kept");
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

    #[test]
    fn windows_layout_info_line() {
        let home = temp_dir("windows-info");
        let launcher = home.join("bin/redvig.cmd");
        let cmd = mcp_command_line(Platform::Windows, &launcher);
        assert!(cmd.starts_with("cmd.exe /d /s /c \"\""), "{cmd}");
        assert!(cmd.contains("redvig.cmd"));
        assert!(cmd.ends_with("\" mcp\""), "{cmd}");
        std::fs::remove_dir_all(&home).ok();
    }
}
