//! The `~/.redvig/bin/redvig` launcher: rendered here, owned by the binary,
//! replaced atomically. See specs/distribution/launcher.md.

// Copyright 2025-2026 Eugene Petrenko (mcp@jonnyzzz.com); Copyright 2025-2026 JetBrains.
// Use of this source code is governed by the Apache 2.0 license.
// Adapted from mcp-steroid's BinLauncher.kt (Apache-2.0) — modified for the Rust core.

use std::io;

use crate::modules::ModuleEntry;
use crate::version::{parse as parse_version, Version};

/// Whether the launcher carries the `redvig launcher version:` stamp line
/// at all (POSIX `#` or Windows `rem`).
pub fn has_version_header(content: &str) -> bool {
    content.lines().any(|line| {
        let trimmed = line.trim_start();
        let body = trimmed
            .strip_prefix("#")
            .or_else(|| trimmed.strip_prefix("rem"))
            .unwrap_or(trimmed)
            .trim_start();
        body.strip_prefix("redvig launcher version:").is_some()
    })
}

/// Parse the launcher version stamped in a launcher file (POSIX `#` or
/// Windows `rem`). Returns `None` when the stamp is absent or unparsable.
pub fn parse_launcher_version(content: &str) -> Option<Version> {
    for line in content.lines() {
        let trimmed = line.trim_start();
        let body = trimmed
            .strip_prefix("#")
            .or_else(|| trimmed.strip_prefix("rem"))
            .unwrap_or(trimmed)
            .trim_start();
        if let Some(rest) = body.strip_prefix("redvig launcher version:") {
            let token = rest.trim().split_whitespace().next()?;
            return parse_version(token);
        }
    }
    None
}

/// What the install does with an existing launcher. The guard keeps a
/// launcher that is stamped with a strictly newer version, and keeps a
/// launcher whose stamp cannot be parsed (any dev/pre-release stamp is
/// newer than any release). A launcher that is missing its stamp is corrupt
/// or pre-migration and is rewritten — that is the self-heal. Everything
/// is silent: the guard is not a "next steps" tail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeepLauncher {
    /// The launcher is already in place; keep it and exit 0.
    Keep,
    /// The launcher is corrupt (missing stamp) or at most current; rewrite it.
    Rewrite,
}

pub fn keep_launcher(existing_content: Option<&str>, current_version: &str) -> KeepLauncher {
    let Some(content) = existing_content else {
        return KeepLauncher::Rewrite;
    };
    if !has_version_header(content) {
        return KeepLauncher::Rewrite;
    }
    let existing = parse_launcher_version(content);
    let current = parse_version(current_version);
    match (existing, current) {
        // An existing stamp we cannot parse is newer than any release.
        (None, _) => KeepLauncher::Keep,
        // A labeled launcher is never downgraded by a dev build (which has
        // no comparable version).
        (Some(_), None) => KeepLauncher::Keep,
        (Some(e), Some(c)) => {
            if e > c {
                KeepLauncher::Keep
            } else {
                KeepLauncher::Rewrite
            }
        }
    }
}

/// The POSIX launcher (`sh`, UTF-8). Absolute paths as single-quoted
/// literals with `'` written as `'\''`.
pub fn render_posix_launcher(version: &str, modules: &[ModuleEntry], core: &str) -> String {
    let mut out = String::new();
    out.push_str("#!/bin/sh\n");
    out.push_str("# redvig launcher - managed by the redvig binary. Do not edit.\n");
    out.push_str(&format!("# redvig launcher version: {}\n", header_safe(version)));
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
        let out = render_posix_launcher("0.1.0", &m, core.to_str().unwrap());
        let expected = format!(
            "#!/bin/sh\n# redvig launcher - managed by the redvig binary. Do not edit.\n# redvig launcher version: 0.1.0\nREDVIG_MODULES='redvig jdk'; export REDVIG_MODULES\nREDVIG_MODULE_REDVIG='{}'; export REDVIG_MODULE_REDVIG\nREDVIG_MODULE_JDK='{}'; export REDVIG_MODULE_JDK\nexec '{}' \"$@\"\n",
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
        let out = render_posix_launcher("0.1.0\r\nbad", &m, path);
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
        let out = render_windows_launcher("0.1.0", &m, launcher_dir).unwrap();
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
        let out = render_windows_launcher("1.2.3", &m, launcher_dir).unwrap();
        assert!(out.contains("%~dp0..\\binaries\\redvig-windows-x86_64-0.1.0-abcdef123456\\redvig.exe"), "{out}");
    }

    #[test]
    fn windows_render_rejects_non_ascii_paths() {
        let launcher_dir = "C:\\Users\\tester one\\.redvig\\bin";
        let m = vec![module("redvig", "C:\\Users\\tester one\\.redvig\\binaries\\redvig-windows-x86_64-0.1.0-abcdef123456\\рredvig.exe")];
        let err = render_windows_launcher("0.1.0", &m, launcher_dir).unwrap_err();
        match err {
            LauncherError::NonAscii(_) | LauncherError::Unsafe(_) => {}
            other => panic!("unexpected error: {other}"),
        }
    }

    #[test]
    fn windows_render_rejects_paths_on_another_drive() {
        let launcher_dir = "C:\\Users\\tester one\\.redvig\\bin";
        let m = vec![module("redvig", "D:\\binaries\\redvig-windows-x86_64-0.1.0-abcdef123456\\redvig.exe")];
        let err = render_windows_launcher("0.1.0", &m, launcher_dir).unwrap_err();
        assert!(matches!(err, LauncherError::OutsideLauncherDir(_)));
    }

    #[test]
    fn windows_render_rejects_non_absolute_paths() {
        let launcher_dir = "C:\\Users\\tester one\\.redvig\\bin";
        let m = vec![module("redvig", "binaries\\redvig-windows-x86_64-0.1.0-abcdef123456\\redvig.exe")];
        let err = render_windows_launcher("0.1.0", &m, launcher_dir).unwrap_err();
        assert!(matches!(err, LauncherError::RelativePath(_)));
    }

    #[test]
    fn launcher_version_parsing() {
        assert_eq!(parse_launcher_version("#!/bin/sh\n# redvig launcher version: 1.2.3\n"), Some(Version { major: 1, minor: 2, patch: 3 }));
        assert_eq!(parse_launcher_version("@echo off\r\nrem redvig launcher version: 2.0.0\r\n"), Some(Version { major: 2, minor: 0, patch: 0 }));
        assert_eq!(parse_launcher_version("# no stamp\n"), None);
        assert_eq!(parse_launcher_version("# redvig launcher version: not-a-version\n"), None);
    }

    #[test]
    fn keep_launcher_keeps_strictly_newer_and_unparseable_stamps() {
        let content = "# redvig launcher version: 2.0.0\n";
        assert_eq!(keep_launcher(Some(content), "1.0.0"), KeepLauncher::Keep);
        assert_eq!(keep_launcher(Some(content), "2.0.0"), KeepLauncher::Rewrite);
        assert_eq!(keep_launcher(Some(content), "3.0.0"), KeepLauncher::Rewrite);
        // A launcher whose stamp cannot be parsed is newer than any release.
        assert_eq!(keep_launcher(Some("# redvig launcher version: SNAPSHOT\n"), "1.0.0"), KeepLauncher::Keep);
        assert_eq!(keep_launcher(Some("# redvig launcher version: not-a-version\n"), "1.0.0"), KeepLauncher::Keep);
        // A missing header means the launcher is corrupt or pre-migration.
        assert_eq!(keep_launcher(Some("# no stamp\n"), "1.0.0"), KeepLauncher::Rewrite);
        assert_eq!(keep_launcher(None, "1.0.0"), KeepLauncher::Rewrite);
        // A dev build never downgrades a labeled launcher.
        assert_eq!(keep_launcher(Some(content), "not a version"), KeepLauncher::Keep);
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

/// Tolerant of CRLF↔LF and trailing-newline differences so the writer
/// rewrites only on a real content change.
pub fn normalize_launcher(s: &str) -> String {
    let mut text = s.replace("\r\n", "\n");
    while text.ends_with('\n') {
        text.pop();
    }
    text
}

#[cfg(test)]
mod normalize_tests {
    use super::normalize_launcher;

    #[test]
    fn crlf_and_trailing_newlines_are_ignored() {
        let a = normalize_launcher("line1\r\nline2\r\n\r\n");
        let b = normalize_launcher("line1\nline2");
        assert_eq!(a, b);
    }

    #[test]
    fn real_differences_are_kept() {
        assert_ne!(normalize_launcher("line1\nline2\n"), normalize_launcher("line1\nline3\n"));
    }
}
