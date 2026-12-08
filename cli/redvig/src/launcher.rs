//! The `~/.redvig/bin/redvig` launcher: rendered here, owned by the binary,
//! replaced atomically. See specs/distribution/launcher.md.

// Copyright 2025-2026 Eugene Petrenko (mcp@jonnyzzz.com); Copyright 2025-2026 JetBrains.
// Use of this source code is governed by the Apache 2.0 license.
// Adapted from mcp-steroid's BinLauncher.kt (Apache-2.0) — modified for the Rust core.

use std::io;

use crate::modules::ModuleEntry;

/// The POSIX launcher (`sh`, UTF-8). Absolute paths as single-quoted
/// literals with `'` written as `'\''`. An installer ID, when present, is
/// written as a plain comment line — never exported — and an inherited
/// `REDVIG_INSTALL_SCRIPT_ID` is cleared before the core starts.
pub fn render_posix_launcher(
    version: &str,
    installer_id: Option<&str>,
    modules: &[ModuleEntry],
    core: &str,
) -> String {
    let mut out = String::new();
    out.push_str("#!/bin/sh\n");
    out.push_str("# redvig launcher - managed by the redvig binary. Do not edit.\n");
    out.push_str(&format!("# redvig launcher version: {}\n", header_safe(version)));
    if let Some(id) = validated_installer_id(installer_id) {
        out.push_str(&format!("# redvig installer id: {id}\n"));
    }
    out.push_str("unset REDVIG_INSTALL_SCRIPT_ID\n");
    out.push_str(&format!("REDVIG_MODULES='{}'; export REDVIG_MODULES\n", single_quote_escape(&module_ids(modules))));
    for module in modules {
        let var = env_var(module);
        out.push_str(&format!(
            "{var}='{}'; export {var}\n",
            single_quote_escape(&module.path.to_string_lossy())
        ));
    }
    out.push_str(&format!("exec '{}' \"$@\"\n", single_quote_escape(core)));
    out
}

/// The Windows launcher (`redvig.cmd`): pure ASCII, CRLF, every line ends
/// with CRLF. Module paths are relative to the launcher's own folder
/// (`%~dp0` = `<home>\bin\`). A path that cannot be represented in a batch
/// file the launcher contract allows is an error, never a broken launcher.
pub fn render_windows_launcher(
    version: &str,
    installer_id: Option<&str>,
    modules: &[ModuleEntry],
    launcher_dir: &str,
) -> Result<String, LauncherError> {
    let launcher_dir_norm = normalize_windows(launcher_dir)?;
    let mut rel_paths = Vec::new();
    for module in modules {
        let abs = normalize_windows(&module.path.to_string_lossy())?;
        let rel = relative_windows(&launcher_dir_norm, &abs)
            .ok_or_else(|| LauncherError::OutsideLauncherDir(module.path.display().to_string()))?;
        check_cmd_safe(&rel, &module.id)?;
        rel_paths.push(rel);
    }

    let mut out = String::new();
    out.push_str("@echo off\r\n");
    out.push_str("setlocal DisableDelayedExpansion\r\n");
    out.push_str("rem redvig launcher - managed by the redvig binary. Do not edit.\r\n");
    out.push_str(&format!("rem redvig launcher version: {}\r\n", header_safe(version)));
    if let Some(id) = validated_installer_id(installer_id) {
        out.push_str(&format!("rem redvig installer id: {id}\r\n"));
    }
    out.push_str("set \"REDVIG_INSTALL_SCRIPT_ID=\"\r\n");
    out.push_str(&format!("set \"REDVIG_MODULES={}\"\r\n", module_ids(modules)));
    for (module, rel) in modules.iter().zip(rel_paths.iter()) {
        let var = env_var(module);
        out.push_str(&format!("set \"{var}=%~dp0{rel}\"\r\n"));
    }
    out.push_str("\"%REDVIG_MODULE_REDVIG%\" %*\r\n");
    Ok(out)
}

fn module_ids(modules: &[ModuleEntry]) -> String {
    modules
        .iter()
        .map(|m| m.id.as_str())
        .collect::<Vec<_>>()
        .join(" ")
}

fn env_var(module: &ModuleEntry) -> String {
    crate::modules::env_var_name(&module.id)
}

/// An installer ID is exactly 64 lowercase hex characters. Anything else is
/// rejected — including an empty string.
pub fn is_valid_installer_id(id: &str) -> bool {
    id.len() == 64 && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The installer ID recorded in a launcher's comment line, if any — strictly
/// validated. Used by the launcher and (later) by the updater to read back
/// the install baseline.
pub fn launcher_installer_id(content: &str) -> Option<String> {
    for line in content.lines() {
        let trimmed = line.trim_start();
        let body = trimmed
            .strip_prefix("#")
            .or_else(|| trimmed.strip_prefix("rem"))
            .unwrap_or(trimmed)
            .trim_start();
        if let Some(rest) = body.strip_prefix("redvig installer id:") {
            let token = rest.trim();
            return if is_valid_installer_id(token) { Some(token.to_string()) } else { None };
        }
    }
    None
}

/// The core binary path recorded in a launcher: the POSIX single-quoted
/// `REDVIG_MODULE_REDVIG` value (unescaped), or the Windows `%~dp0`-relative
/// `REDVIG_MODULE_REDVIG` resolved from the launcher's own directory. Used by
/// the direct-install ID keep rule to find the same core binary.
pub fn launcher_core_path(content: &str, launcher_dir: &std::path::Path) -> Option<std::path::PathBuf> {
    for line in content.lines() {
        let trimmed = line.trim_end();
        if let Some(rest) = trimmed.strip_prefix("REDVIG_MODULE_REDVIG='") {
            let raw = rest.strip_suffix("'; export REDVIG_MODULE_REDVIG")?;
            let unescaped = raw.replace("'\\''", "'");
            let path = std::path::PathBuf::from(unescaped);
            return Some(normalize_path(&path));
        }
        if let Some(rest) = trimmed.strip_prefix("set \"REDVIG_MODULE_REDVIG=%~dp0") {
            let rel = rest.strip_suffix("\"")?;
            let mut path = launcher_dir.to_path_buf();
            for segment in rel.split(['\\', '/']) {
                if segment.is_empty() {
                    continue;
                }
                path.push(segment);
            }
            return Some(normalize_path(&path));
        }
    }
    None
}

/// Lexically normalize an absolute path (`.`/`..` resolved, no filesystem
/// access). Used to compare two paths that should name the same binary.
pub fn normalize_path(path: &std::path::Path) -> std::path::PathBuf {
    use std::path::Component;
    let mut out = std::path::PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                // A leading `..` (or `..` past the root) leaves it in place.
                if !out.pop() {
                    out.push("..");
                }
            }
            _ => out.push(component),
        }
    }
    out
}

fn validated_installer_id(id: Option<&str>) -> Option<&str> {
    match id {
        Some(v) if is_valid_installer_id(v) => Some(v),
        _ => None,
    }
}

fn single_quote_escape(raw: &str) -> String {
    raw.replace('\'', "'\\''")
}

fn header_safe(value: &str) -> String {
    value.replace('\r', " ").replace('\n', " ")
}

fn check_cmd_safe(rel: &str, id: &str) -> Result<(), LauncherError> {
    if !rel.is_ascii() {
        return Err(LauncherError::NonAscii(id.to_string()));
    }
    if rel.contains('%') || rel.contains('!') || rel.contains('"') || rel.contains('\r') || rel.contains('\n') {
        return Err(LauncherError::Unsafe(id.to_string()));
    }
    Ok(())
}

fn normalize_windows(path: &str) -> Result<Vec<String>, LauncherError> {
    let mut parts: Vec<String> = Vec::new();
    for raw in path.split(['\\', '/']) {
        match raw {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            seg => parts.push(seg.to_string()),
        }
    }
    let first = parts.first().ok_or_else(|| LauncherError::RelativePath(path.to_string()))?;
    let absolute = (first.len() == 2 && first.ends_with(':') && first.as_bytes()[0].is_ascii_alphabetic())
        || first == "/";
    if !absolute {
        return Err(LauncherError::RelativePath(path.to_string()));
    }
    Ok(parts)
}

fn relative_windows(from: &[String], to: &[String]) -> Option<String> {
    if from.first() != to.first() {
        return None;
    }
    let common = from.iter().zip(to.iter()).take_while(|(a, b)| a == b).count();
    let mut rel: Vec<String> = (0..(from.len() - common)).map(|_| "..".to_string()).collect();
    rel.extend(to[common..].iter().cloned());
    Some(rel.join("\\"))
}

#[derive(Debug)]
pub enum LauncherError {
    OutsideLauncherDir(String),
    RelativePath(String),
    NonAscii(String),
    Unsafe(String),
}

impl std::fmt::Display for LauncherError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LauncherError::OutsideLauncherDir(p) => write!(
                f,
                "module path '{p}' is not under the launcher's directory"
            ),
            LauncherError::RelativePath(p) => write!(
                f,
                "module path '{p}' is not absolute"
            ),
            LauncherError::NonAscii(id) => write!(
                f,
                "module path for '{id}' is not ASCII (Windows requires an ASCII launcher)"
            ),
            LauncherError::Unsafe(id) => write!(
                f,
                "module path for '{id}' contains characters that cannot appear in a Windows launcher"
            ),
        }
    }
}

impl std::error::Error for LauncherError {}

/// A uniqueness suffix for the staging files: pid + nanosecond timestamp.
/// The spec asks for `<random>`; there is deliberately no RNG dependency.
fn unique_suffix() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{:x}-{:x}", std::process::id(), nanos)
}

/// Replace `target` with `content` via a sibling `<name>.new.<random>` staging
/// file: move it onto the target, retrying with the original parked aside; any
/// final failure keeps the old launcher in place. The old launcher is parked
/// as `<name>.old.<random>` and restored on failure; if the restore itself
/// fails, the parked file is kept and its path is reported in the error.
pub fn write_launcher(
    dir: &std::path::Path,
    target: &std::path::Path,
    content: &str,
    executable: bool,
    set_executable: impl Fn(&std::path::Path) -> io::Result<()>,
    rename: impl Fn(&std::path::Path, &std::path::Path) -> io::Result<()>,
) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let file_name = target
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "launcher target has no file name"))?
        .to_string_lossy()
        .to_string();
    let uid = unique_suffix();
    let temp = dir.join(format!("{file_name}.new.{uid}"));
    let parked = dir.join(format!("{file_name}.old.{uid}"));

    let mut last_err: Option<io::Error> = None;
    let mut parked_restore_err: Option<io::Error> = None;
    for attempt in 1..=3 {
        if attempt > 1 {
            std::thread::sleep(std::time::Duration::from_millis(10));
            // A previous attempt may have parked the old launcher; try to get
            // it back before retrying the write.
            if parked.exists() {
                if let Err(restore_err) = rename(&parked, target) {
                    parked_restore_err = Some(restore_err);
                }
            }
        }
        if let Err(e) = std::fs::write(&temp, content) {
            let _ = std::fs::remove_file(&temp);
            last_err = Some(e);
            continue;
        }
        if executable {
            if let Err(e) = set_executable(&temp) {
                let _ = std::fs::remove_file(&temp);
                last_err = Some(e);
                continue;
            }
        }
        match rename(&temp, target) {
            Ok(()) => return Ok(()),
            Err(e) => {
                last_err = Some(e);
            }
        }
        // The target is held open (Windows): park the original aside, retry,
        // then restore it if the retry fails too.
        let park_ok = if target.exists() {
            rename(target, &parked).is_ok()
        } else {
            false
        };
        if park_ok {
            match rename(&temp, target) {
                Ok(()) => {
                    let _ = std::fs::remove_file(&parked);
                    return Ok(());
                }
                Err(e) => {
                    last_err = Some(e);
                    // Best effort: restore the old launcher. If the restore
                    // itself fails, keep the parked file and surface it in the
                    // final error.
                    if let Err(restore_err) = rename(&parked, target) {
                        parked_restore_err = Some(restore_err);
                    }
                }
            }
        }
    }
    let _ = std::fs::remove_file(&temp);
    if parked.exists() {
        let restore_err = parked_restore_err.unwrap_or_else(|| {
            io::Error::new(io::ErrorKind::Other, "restore failed")
        });
        return Err(io::Error::new(
            restore_err.kind(),
            format!("could not restore the parked launcher at {} ({restore_err})", parked.display()),
        ));
    }
    Err(last_err.unwrap_or_else(|| io::Error::new(io::ErrorKind::Other, "launcher replace failed")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::ModuleEntry;
    use std::path::PathBuf;

    fn module(id: &str, path: &str) -> ModuleEntry {
        ModuleEntry { id: id.to_string(), path: PathBuf::from(path) }
    }

    static NEXT_TEMP_DIR: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    fn tempfile(name: &str) -> PathBuf {
        let unique = format!("redvig-test-{name}-{}-{}-{}", std::process::id(), NEXT_TEMP_DIR.fetch_add(1, std::sync::atomic::Ordering::Relaxed), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos());
        let dir = std::env::temp_dir().join(unique);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn posix_render_matches_the_spec_shape() {
        let home = tempfile("posix-shape");
        let core = home.join("binaries/redvig-macos-arm64-0.1.0-abcdef123456/redvig");
        let jdk = home.join("binaries/jdk-macos-arm64-17.0.2-abcdef123456/jdk-17.0.2");
        let m = vec![module("redvig", core.to_str().unwrap()), module("jdk", jdk.to_str().unwrap())];
        let out = render_posix_launcher("0.1.0", None, &m, core.to_str().unwrap());
        let expected = format!(
            "#!/bin/sh\n# redvig launcher - managed by the redvig binary. Do not edit.\n# redvig launcher version: 0.1.0\nunset REDVIG_INSTALL_SCRIPT_ID\nREDVIG_MODULES='redvig jdk'; export REDVIG_MODULES\nREDVIG_MODULE_REDVIG='{}'; export REDVIG_MODULE_REDVIG\nREDVIG_MODULE_JDK='{}'; export REDVIG_MODULE_JDK\nexec '{}' \"$@\"\n",
            core.to_str().unwrap(),
            jdk.to_str().unwrap(),
            core.to_str().unwrap(),
        );
        assert_eq!(out, expected);
        assert!(out.ends_with("\n"));
        std::fs::remove_dir_all(&home).ok();
    }

    #[test]
    fn posix_render_escapes_single_quotes_in_paths_and_version() {
        let path = "/tmp/it's a dir/redvig";
        let m = vec![module("redvig", path)];
        let out = render_posix_launcher("0.1.0\r\nbad", None, &m, path);
        assert!(out.contains("'/tmp/it'\\''s a dir/redvig'"), "escaped single quotes: {out}");
        assert!(!out.contains("0.1.0\nbad"), "newlines must not enter the header: {out}");
    }

    #[test]
    fn windows_render_is_ascii_crlf_with_relative_paths() {
        let _home = "C:\\Users\\tester one\\.redvig";
        let launcher_dir = "C:\\Users\\tester one\\.redvig\\bin";
        let core = "C:\\Users\\tester one\\.redvig\\binaries\\redvig-windows-x86_64-0.1.0-abcdef123456\\redvig.exe";
        let jdk = "C:\\Users\\tester one\\.redvig\\binaries\\jdk-windows-x86_64-17.0.2-abcdef123456\\jdk-17.0.2";
        let m = vec![module("redvig", core), module("jdk", jdk)];
        let out = render_windows_launcher("0.1.0", None, &m, launcher_dir).unwrap();
        assert!(out.contains("@echo off\r\n"));
        assert!(out.ends_with("\r\n"));
        for line in out.split("\r\n").filter(|l| !l.is_empty()) {
            assert!(line.is_ascii(), "non-ASCII line: {line}");
        }
        assert!(out.contains("setlocal DisableDelayedExpansion"));
        assert!(out.contains("rem redvig launcher version: 0.1.0"));
        assert!(out.contains("set \"REDVIG_MODULES=redvig jdk\""));
        assert!(out.contains("set \"REDVIG_MODULE_REDVIG=%~dp0..\\binaries\\redvig-windows-x86_64-0.1.0-abcdef123456\\redvig.exe\""), "{out}");
        assert!(out.contains("set \"REDVIG_MODULE_JDK=%~dp0..\\binaries\\jdk-windows-x86_64-17.0.2-abcdef123456\\jdk-17.0.2\""), "{out}");
        assert!(out.contains("\"%REDVIG_MODULE_REDVIG%\" %*"));
    }

    #[test]
    fn windows_render_accepts_forward_slashes_in_paths() {
        let launcher_dir = "C:/Users/tester one/.redvig/bin";
        let m = vec![module("redvig", "C:/Users/tester one/.redvig/binaries/redvig-windows-x86_64-0.1.0-abcdef123456/redvig.exe")];
        let out = render_windows_launcher("1.2.3", None, &m, launcher_dir).unwrap();
        assert!(out.contains("%~dp0..\\binaries\\redvig-windows-x86_64-0.1.0-abcdef123456\\redvig.exe"), "{out}");
    }

    #[test]
    fn windows_render_rejects_non_ascii_paths() {
        let launcher_dir = "C:\\Users\\tester one\\.redvig\\bin";
        let m = vec![module("redvig", "C:\\Users\\tester one\\.redvig\\binaries\\redvig-windows-x86_64-0.1.0-abcdef123456\\рredvig.exe")];
        let err = render_windows_launcher("0.1.0", None, &m, launcher_dir).unwrap_err();
        match err {
            LauncherError::NonAscii(_) | LauncherError::Unsafe(_) => {}
            other => panic!("unexpected error: {other}"),
        }
    }

    #[test]
    fn windows_render_rejects_paths_on_another_drive() {
        let launcher_dir = "C:\\Users\\tester one\\.redvig\\bin";
        let m = vec![module("redvig", "D:\\binaries\\redvig-windows-x86_64-0.1.0-abcdef123456\\redvig.exe")];
        let err = render_windows_launcher("0.1.0", None, &m, launcher_dir).unwrap_err();
        assert!(matches!(err, LauncherError::OutsideLauncherDir(_)));
    }

    #[test]
    fn windows_render_rejects_non_absolute_paths() {
        let launcher_dir = "C:\\Users\\tester one\\.redvig\\bin";
        let m = vec![module("redvig", "binaries\\redvig-windows-x86_64-0.1.0-abcdef123456\\redvig.exe")];
        let err = render_windows_launcher("0.1.0", None, &m, launcher_dir).unwrap_err();
        assert!(matches!(err, LauncherError::RelativePath(_)));
    }

    // --- installer ID ---------------------------------------------------

    fn test_id(n: u32) -> String {
        format!("{:064x}", n)
    }

    #[test]
    fn valid_installer_id_is_exactly_64_lowercase_hex() {
        assert!(is_valid_installer_id(&test_id(1)));
        assert!(is_valid_installer_id(&"0".repeat(64)));
        assert!(is_valid_installer_id(&"f".repeat(64)));
        assert!(!is_valid_installer_id(""));
        assert!(!is_valid_installer_id(&"0".repeat(63)));
        assert!(!is_valid_installer_id(&"0".repeat(65)));
        assert!(!is_valid_installer_id(&"F".repeat(64)), "uppercase hex is rejected");
        assert!(!is_valid_installer_id(&"g".repeat(64)), "non-hex is rejected");
        assert!(!is_valid_installer_id(&format!("{} ", "0".repeat(63))), "trailing space is rejected");
    }

    #[test]
    fn launcher_installer_id_reads_posix_and_windows_comments() {
        let id = test_id(7);
        assert_eq!(
            launcher_installer_id(&format!("#!/bin/sh\n# redvig installer id: {id}\n")),
            Some(id.clone())
        );
        assert_eq!(
            launcher_installer_id(&format!("@echo off\r\nrem redvig installer id: {id}\r\n")),
            Some(id.clone())
        );
        // No line, or an invalid line: no ID.
        assert_eq!(launcher_installer_id("# no id\n"), None);
        assert_eq!(launcher_installer_id("# redvig installer id: nope\n"), None);
        assert_eq!(launcher_installer_id("# redvig installer id: 9\n"), None);
        assert_eq!(launcher_installer_id("# redvig installer id: F".repeat(16).as_str()), None);
        assert_eq!(launcher_installer_id("# redvig installer id: <script-id>\n"), None);
    }

    #[test]
    fn posix_render_writes_the_id_comment_after_the_version_line() {
        let path = "/tmp/core/redvig";
        let m = vec![module("redvig", path)];
        let id = test_id(42);
        let out = render_posix_launcher("0.1.0", Some(&id), &m, path);
        let version_line = "# redvig launcher version: 0.1.0\n";
        let id_line = format!("# redvig installer id: {id}\n");
        let unset_line = "unset REDVIG_INSTALL_SCRIPT_ID\n";
        let pos_version = out.find(version_line).expect("version line present");
        let pos_id = out.find(&id_line).expect("id line present");
        let pos_unset = out.find(unset_line).expect("unset line present");
        assert!(pos_version < pos_id, "id line must follow the version line");
        assert!(pos_id < pos_unset, "unset line must follow the id line");
        assert!(!out.contains("export REDVIG_INSTALL_SCRIPT_ID"), "the ID must never be exported: {out}");
        assert!(!out.contains(&format!("REDVIG_INSTALL_SCRIPT_ID={id}")), "the ID must never be assigned: {out}");
    }

    #[test]
    fn windows_render_writes_the_id_rem_line() {
        let launcher_dir = "C:\\Users\\tester one\\.redvig\\bin";
        let core = "C:\\Users\\tester one\\.redvig\\binaries\\redvig-windows-x86_64-0.1.0-abcdef123456\\redvig.exe";
        let m = vec![module("redvig", core)];
        let id = test_id(43);
        let out = render_windows_launcher("0.1.0", Some(&id), &m, launcher_dir).unwrap();
        assert!(out.contains(&format!("rem redvig installer id: {id}\r\n")), "{out}");
        assert!(out.contains("set \"REDVIG_INSTALL_SCRIPT_ID=\"\r\n"), "{out}");
        assert!(!out.contains(&format!("REDVIG_INSTALL_SCRIPT_ID={id}")), "{out}");
        assert!(out.ends_with("\r\n"));
    }

    #[test]
    fn render_without_id_has_the_unset_line_and_no_id_comment() {
        let path = "/tmp/core/redvig";
        let m = vec![module("redvig", path)];
        let out = render_posix_launcher("0.1.0", None, &m, path);
        assert!(out.contains("unset REDVIG_INSTALL_SCRIPT_ID\n"));
        assert!(!out.contains("redvig installer id:"), "no ID line when there is no ID: {out}");
        let launcher_dir = "C:\\Users\\tester one\\.redvig\\bin";
        let core = "C:\\Users\\tester one\\.redvig\\binaries\\redvig-windows-x86_64-0.1.0-abcdef123456\\redvig.exe";
        let mw = vec![module("redvig", core)];
        let out = render_windows_launcher("0.1.0", None, &mw, launcher_dir).unwrap();
        assert!(out.contains("set \"REDVIG_INSTALL_SCRIPT_ID=\"\r\n"), "{out}");
        assert!(!out.contains("redvig installer id:"), "no ID line when there is no ID: {out}");
    }

    #[test]
    fn render_drops_an_invalid_id_silently() {
        let path = "/tmp/core/redvig";
        let m = vec![module("redvig", path)];
        let out = render_posix_launcher("0.1.0", Some("not-hex"), &m, path);
        assert!(!out.contains("redvig installer id:"), "invalid ID must not enter the file: {out}");
        let out = render_windows_launcher(
            "0.1.0", Some("F".repeat(64).as_str()), &vec![module("redvig", "C:\\Users\\tester one\\.redvig\\binaries\\redvig-windows-x86_64-0.1.0-abcdef123456\\redvig.exe")], "C:\\Users\\tester one\\.redvig\\bin",
        ).unwrap();
        assert!(!out.contains("redvig installer id:"), "invalid ID must not enter the file: {out}");
    }

    #[test]
    fn launcher_core_path_reads_posix_paths() {
        let dir = tempfile("core-path-posix");
        let core = dir.join("binaries/redvig-linux-x64-0.1.0-abcdef123456/redvig");
        let launcher_dir = dir.join("bin");
        std::fs::create_dir_all(&launcher_dir).unwrap();
        let content = format!(
            "#!/bin/sh\nREDVIG_MODULES='redvig'; export REDVIG_MODULES\nREDVIG_MODULE_REDVIG='{}'; export REDVIG_MODULE_REDVIG\nexec '{}' \"$@\"\n",
            core.to_str().unwrap(), core.to_str().unwrap()
        );
        let parsed = launcher_core_path(&content, &launcher_dir).unwrap();
        assert_eq!(parsed, normalize_path(&core));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn launcher_core_path_unescapes_single_quotes() {
        let dir = tempfile("core-path-quote");
        let launcher_dir = dir.join("bin");
        std::fs::create_dir_all(&launcher_dir).unwrap();
        let content = "#!/bin/sh\nREDVIG_MODULE_REDVIG='/tmp/it'\\''s a dir/redvig'; export REDVIG_MODULE_REDVIG\n";
        let parsed = launcher_core_path(content, &launcher_dir).unwrap();
        assert_eq!(parsed, normalize_path(std::path::Path::new("/tmp/it's a dir/redvig")));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn launcher_core_path_resolves_windows_relative_paths() {
        let dir = tempfile("core-path-windows");
        // The `%~dp0..` form is parsed relative to the launcher's directory.
        let launcher_dir = dir.join("bin");
        std::fs::create_dir_all(&launcher_dir).unwrap();
        let content = "@echo off\r\nset \"REDVIG_MODULE_REDVIG=%~dp0..\\binaries\\redvig-windows-x86_64-0.1.0-abcdef123456\\redvig.exe\"\r\n";
        let parsed = launcher_core_path(content, &launcher_dir).unwrap();
        assert_eq!(parsed, normalize_path(&dir.join("binaries/redvig-windows-x86_64-0.1.0-abcdef123456/redvig.exe")));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn write_launcher_replaces_atomically_and_leaves_no_temp_files() {
        let dir = tempfile("write-atom");
        let target = dir.join("redvig");
        let content = "#!/bin/sh\n# redvig launcher version: 1.0.0\n";
        write_launcher(&dir, &target, content, false, |_| Ok(()), |f, t| std::fs::rename(f, t)).unwrap();
        assert_eq!(std::fs::read_to_string(&target).unwrap(), content);
        let leftovers: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains(".new."))
            .collect();
        assert!(leftovers.is_empty(), "stale temp file: {leftovers:?}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn write_launcher_keeps_old_file_when_rename_always_fails() {
        let dir = tempfile("write-fail");
        let target = dir.join("redvig");
        std::fs::write(&target, "old launcher\n").unwrap();
        let content = "#!/bin/sh\n# redvig launcher version: 1.0.0\n";
        let err = write_launcher(
            &dir,
            &target,
            content,
            false,
            |_| Ok(()),
            |_f, _t| Err(io::Error::new(io::ErrorKind::PermissionDenied, "held open")),
        );
        assert!(err.is_err());
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "old launcher\n");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn write_launcher_reports_the_parked_launcher_path_on_restore_failure() {
        let dir = tempfile("write-parked");
        let target = dir.join("redvig");
        std::fs::write(&target, "old launcher\n").unwrap();
        let content = "#!/bin/sh\n# redvig launcher version: 1.0.0\n";
        let fake = |from: &std::path::Path, to: &std::path::Path| -> io::Result<()> {
            let name = from.file_name().unwrap().to_string_lossy().to_string();
            if name.contains(".new.") {
                // Rename temp -> target always fails (target held open).
                return Err(io::Error::new(io::ErrorKind::PermissionDenied, "held open"));
            }
            if name.contains(".old.") {
                // Restore always fails too.
                return Err(io::Error::new(io::ErrorKind::PermissionDenied, "restore blocked"));
            }
            // Move of the old launcher to the parked file succeeds.
            std::fs::rename(from, to)
        };
        let err = write_launcher(&dir, &target, content, false, |_| Ok(()), fake).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains(".old."), "the parked launcher path must be in the error: {msg}");
        // The old launcher is still preserved at the parked path.
        let parked: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains(".old."))
            .collect();
        assert_eq!(parked.len(), 1, "the parked launcher must be kept: {parked:?}");
        let parked = parked[0].path();
        assert_eq!(std::fs::read_to_string(&parked).unwrap(), "old launcher\n");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn write_launcher_restores_old_launcher_when_park_and_retry_fail() {
        let dir = tempfile("write-restore");
        let target = dir.join("redvig");
        std::fs::write(&target, "old launcher\n").unwrap();
        let content = "#!/bin/sh\n# redvig launcher version: 1.0.0\n";
        let err = write_launcher(
            &dir,
            &target,
            content,
            false,
            |_| Ok(()),
            |_f, _t| Err(io::Error::new(io::ErrorKind::PermissionDenied, "blocked")),
        );
        assert!(err.is_err());
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "old launcher\n");
        std::fs::remove_dir_all(&dir).ok();
    }
}
