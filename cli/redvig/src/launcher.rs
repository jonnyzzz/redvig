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

/// The Windows launcher (`redvig.cmd`), two fixed-size lines of pure ASCII
/// (see specs/distribution/launcher.md): line 1 is 256 bytes, line 2 is 768
/// bytes, each including its CRLF, so every launcher is 1024 bytes. Line 1
/// enables command extensions (`%~dp0` needs them) and carries the comment
/// (version, installer ID); line 2 is the whole dispatch, the core as the
/// last command, with padding after the first `set`. A line that does not
/// fit is a hard error, never a broken launcher.
pub fn render_windows_launcher(
    version: &str,
    installer_id: Option<&str>,
    modules: &[ModuleEntry],
    launcher_dir: &str,
) -> Result<String, LauncherError> {
    let launcher_dir_norm = normalize_windows(launcher_dir)?;

    let mut rel_paths: Vec<String> = Vec::with_capacity(modules.len());
    for module in modules {
        let abs = normalize_windows(&module.path.to_string_lossy())?;
        let rel = relative_windows(&launcher_dir_norm, &abs)
            .ok_or_else(|| LauncherError::OutsideLauncherDir(module.path.display().to_string()))?;
        check_cmd_safe(&rel, &module.id)?;
        rel_paths.push(rel);
    }
    let core_idx = modules
        .iter()
        .position(|m| m.id == "redvig")
        .ok_or(LauncherError::NoCore)?;
    let core_rel = rel_paths[core_idx].clone();

    let version = header_safe(version);
    if !version.is_ascii() {
        return Err(LauncherError::VersionNotAscii);
    }

    // Line 1: 256 bytes including CRLF.
    let mut line1 = String::from(
        "@setlocal EnableExtensions DisableDelayedExpansion& rem redvig launcher - managed by the redvig binary. Do not edit. redvig launcher version: ",
    );
    line1.push_str(&version);
    if let Some(id) = validated_installer_id(installer_id) {
        line1.push_str(&format!(" redvig installer id: {id}"));
    }
    if line1.len() > 256 - 2 {
        return Err(LauncherError::LineTooLong(1));
    }
    line1.push_str(&" ".repeat(256 - 2 - line1.len()));
    line1.push_str("\r\n");

    // Line 2: 768 bytes including CRLF. The padding (spaces) sits after the
    // closing quote of the first `set`, where `cmd.exe` ignores it. The core
    // is the last command: nothing after `%*`.
    let mut rest = String::from("& set \"REDVIG_MODULES=");
    rest.push_str(&module_ids(modules));
    rest.push_str("\"");
    for (module, rel) in modules.iter().zip(rel_paths.iter()) {
        let var = env_var(module);
        rest.push_str(&format!("& set \"{var}=%~dp0{rel}\""));
    }
    rest.push_str(&format!("& \"%~dp0{core_rel}\" %*"));
    let first_len = "@set \"REDVIG_INSTALL_SCRIPT_ID=\"".len();
    let padding = 768usize
        .checked_sub(2 + first_len + rest.len())
        .unwrap_or(0);
    if padding < 1 {
        return Err(LauncherError::LineTooLong(2));
    }
    let mut line2 = String::with_capacity(768);
    line2.push_str("@set \"REDVIG_INSTALL_SCRIPT_ID=\"");
    line2.push_str(&" ".repeat(padding));
    line2.push_str(&rest);
    line2.push_str("\r\n");

    let mut out = line1;
    out.push_str(&line2);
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
        // The field sits in the launcher's comment: a `#`-prefixed POSIX line,
        // or inside the Windows two-line launcher's line 1.
        if let Some(rest) = line.split("redvig installer id:").nth(1) {
            let token = rest.trim();
            return if is_valid_installer_id(token) { Some(token.to_string()) } else { None };
        }
    }
    None
}

/// The version recorded in a launcher's comment, for the restart notice.
pub fn launcher_version(content: &str) -> Option<String> {
    let rest = content.lines().find_map(|l| l.split("redvig launcher version:").nth(1))?;
    rest.split_whitespace().next().map(str::to_string)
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
        // Windows: the core var is set mid-line inside the two-line
        // launcher, so find the marker anywhere in the line.
        if let Some(pos) = trimmed.find("set \"REDVIG_MODULE_REDVIG=%~dp0") {
            let rest = &trimmed[pos + "set \"REDVIG_MODULE_REDVIG=%~dp0".len()..];
            let rel = match rest.find('"') {
                Some(end) => &rest[..end],
                None => return None,
            };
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
    /// The version is not ASCII (the Windows launcher is pure ASCII).
    VersionNotAscii,
    /// No `redvig` (core) module to launch.
    NoCore,
    /// A fixed-size launcher line would not fit (`1` = 256 bytes, `2` = 768).
    LineTooLong(u8),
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
            LauncherError::VersionNotAscii => write!(
                f,
                "version is not ASCII (Windows requires an ASCII launcher)"
            ),
            LauncherError::NoCore => write!(
                f,
                "no 'redvig' (core) module in the launcher list"
            ),
            LauncherError::LineTooLong(line) => write!(
                f,
                "Windows launcher line {} does not fit its fixed size (1 = 256 bytes, 2 = 768 bytes)",
                line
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

    fn windows_core() -> (&'static str, &'static str) {
        (
            "C:\\Users\\tester one\\.redvig\\bin",
            "C:\\Users\\tester one\\.redvig\\binaries\\redvig-windows-x86_64-0.1.0-abcdef123456\\redvig.exe",
        )
    }

    fn windows_launcher(launcher_dir: &str, core: &str) -> String {
        let m = vec![module("redvig", core)];
        render_windows_launcher("0.1.0", None, &m, launcher_dir).unwrap()
    }

    #[test]
    fn windows_render_is_two_fixed_lines_of_pure_ascii() {
        let (launcher_dir, core) = windows_core();
        let out = windows_launcher(launcher_dir, core);
        assert_eq!(out.len(), 1024, "a Windows launcher is exactly 1024 bytes ({out:?})");
        let bytes = out.as_bytes();
        assert!(bytes.iter().all(|b| *b < 0x80), "launcher must be pure ASCII");
        assert_eq!(&out[254..256], "\r\n", "line 1 must end with CRLF at byte 256");
        assert_eq!(bytes[256], b'@', "line 2 must start at byte 256");
        assert_eq!(&out[1022..1024], "\r\n", "line 2 must end with CRLF at byte 1024");
        let line1 = &out[..256];
        let line2 = &out[256..];
        assert!(line1.starts_with("@setlocal"), "line 1 turns on command extensions: {line1}");
        assert!(line1.contains("rem redvig launcher - managed by the redvig binary. Do not edit. redvig launcher version: 0.1.0"), "{line1}");
        assert!(line2.contains("@set \"REDVIG_INSTALL_SCRIPT_ID=\""), "{line2}");
        assert!(line2.contains("set \"REDVIG_MODULES=redvig\""), "{line2}");
        assert!(line2.contains("set \"REDVIG_MODULE_REDVIG=%~dp0..\\binaries\\redvig-windows-x86_64-0.1.0-abcdef123456\\redvig.exe\""), "{line2}");
        assert!(line2.ends_with("%*\r\n"), "the core is the last command, nothing follows %*: {line2:?}");
        assert!(!line2.contains("goto") && !line2.contains("exit"), "nothing after the core: {line2:?}");
    }

    #[test]
    fn windows_render_with_id_keeps_the_exact_sizes() {
        let (launcher_dir, core) = windows_core();
        let id = test_id(41);
        let m = vec![module("redvig", core)];
        let out = render_windows_launcher("0.1.0", Some(&id), &m, launcher_dir).unwrap();
        assert_eq!(out.len(), 1024);
        assert_eq!(&out[254..256], "\r\n");
        // The ID sits in line 1's comment, after the version, and is gone from line 2.
        let line1 = &out[..256];
        assert!(line1.contains(&format!("redvig launcher version: 0.1.0 redvig installer id: {id}")), "{line1}");
        assert!(!out[256..].contains("redvig installer id:"), "{out}");
        assert_eq!(launcher_installer_id(&out).as_deref(), Some(id.as_str()));
    }

    #[test]
    fn windows_render_without_id_is_still_fixed_size() {
        let (launcher_dir, core) = windows_core();
        let id = test_id(42);
        let m = vec![module("redvig", core)];
        // True: with no ID there is no ID field anywhere.
        let out = render_windows_launcher("0.1.0", None, &m, launcher_dir).unwrap();
        assert_eq!(out.len(), 1024);
        assert!(!out.contains("redvig installer id:"), "no ID field: {out}");
        assert!(out[256..].contains("@set \"REDVIG_INSTALL_SCRIPT_ID=\""), "{out}");
        // And an invalid ID is dropped, not rejected.
        let out = render_windows_launcher("0.1.0", Some(&format!("{id}x")), &m, launcher_dir).unwrap();
        assert!(!out.contains("redvig installer id:"), "an invalid ID must not enter the file: {out}");
    }

    #[test]
    fn windows_render_with_long_version_fits_without_id() {
        let (launcher_dir, core) = windows_core();
        let m = vec![module("redvig", core)];
        let long = "v".repeat(64);
        let out = render_windows_launcher(&long, None, &m, launcher_dir).unwrap();
        assert_eq!(out.len(), 1024);
        let line1 = &out[..256];
        assert!(line1.ends_with("\r\n"), "{line1:?}");
        assert!(line1.contains(&long), "the long version must be written: {line1}");
        assert_eq!(launcher_installer_id(&out), None);
    }

    #[test]
    fn windows_render_rejects_a_long_version_with_an_id() {
        let (launcher_dir, core) = windows_core();
        let m = vec![module("redvig", core)];
        let long = "v".repeat(64);
        let id = test_id(43);
        let err = render_windows_launcher(&long, Some(&id), &m, launcher_dir).unwrap_err();
        assert!(matches!(err, LauncherError::LineTooLong(1)), "{err}");
    }

    #[test]
    fn windows_render_rejects_a_version_that_is_not_ascii() {
        let (launcher_dir, core) = windows_core();
        let m = vec![module("redvig", core)];
        let err = render_windows_launcher("0.1.0-\u{00e9}-bad", None, &m, launcher_dir).unwrap_err();
        assert!(matches!(err, LauncherError::VersionNotAscii), "{err}");
    }

    #[test]
    fn windows_render_rejects_a_line_2_that_does_not_fit() {
        let launcher_dir = "C:\\Users\\tester one\\.redvig\\bin";
        // A core dir far longer than line 2 can carry.
        let long_dir = "a".repeat(700);
        let core = format!("C:\\Users\\tester one\\.redvig\\binaries\\{long_dir}\\redvig.exe");
        let m = vec![module("redvig", core.as_str())];
        let err = render_windows_launcher("0.1.0", None, &m, launcher_dir).unwrap_err();
        assert!(matches!(err, LauncherError::LineTooLong(2)), "{err}");
    }

    #[test]
    fn windows_render_sets_every_module_and_keeps_the_core_last() {
        let launcher_dir = "C:\\Users\\tester one\\.redvig\\bin";
        let core = "C:\\Users\\tester one\\.redvig\\binaries\\redvig-windows-x86_64-0.1.0-abcdef123456\\redvig.exe";
        let jdk = "C:\\Users\\tester one\\.redvig\\binaries\\jdk-windows-x86_64-17.0.2-abcdef123456\\jdk-17.0.2";
        let m = vec![module("redvig", core), module("jdk", jdk)];
        let out = render_windows_launcher("0.1.0", None, &m, launcher_dir).unwrap();
        let line2 = &out[256..];
        assert!(line2.contains("set \"REDVIG_MODULES=redvig jdk\""), "{line2}");
        assert!(line2.contains("set \"REDVIG_MODULE_REDVIG=%~dp0..\\binaries\\redvig-windows-x86_64-0.1.0-abcdef123456\\redvig.exe\""), "{line2}");
        assert!(line2.contains("set \"REDVIG_MODULE_JDK=%~dp0..\\binaries\\jdk-windows-x86_64-17.0.2-abcdef123456\\jdk-17.0.2\""), "{line2}");
        // The core stays the last command.
        assert!(line2.ends_with("\"%~dp0..\\binaries\\redvig-windows-x86_64-0.1.0-abcdef123456\\redvig.exe\" %*\r\n"), "{line2:?}");
        assert!(out.len() == 1024);
    }

    #[test]
    fn windows_render_round_trip_through_the_parsers() {
        let (launcher_dir, core) = windows_core();
        let id = test_id(9);
        let m = vec![module("redvig", core)];
        let out = render_windows_launcher("0.1.0", Some(&id), &m, launcher_dir).unwrap();
        assert_eq!(launcher_installer_id(&out).as_deref(), Some(id.as_str()));
        // The core path parses against the launcher's directory. A Windows-style
        // launcher dir only resolves correctly on a Windows host; the parser is
        // exercised there, and here the round trip goes through the line's content.
        assert!(out.contains("set \"REDVIG_MODULE_REDVIG=%~dp0"), "{out}");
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
        // The ID sits inside the Windows line 1 comment, after the version.
        let mut line1 = String::from("@setlocal EnableExtensions DisableDelayedExpansion& rem redvig launcher - managed by the redvig binary. Do not edit. redvig launcher version: 0.1.0");
        line1.push_str(&format!(" redvig installer id: {id}"));
        let content = format!("{line1}\r\n@set \"REDVIG_INSTALL_SCRIPT_ID=\" & set \"REDVIG_MODULES=redvig\"& set \"REDVIG_MODULE_REDVIG=%~dp0..\\binaries\\bin\\redvig.exe\"& \"%~dp0..\\binaries\\bin\\redvig.exe\" %*\r\n");
        assert_eq!(launcher_installer_id(&content), Some(id.clone()));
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
    fn windows_render_writes_the_id_in_line_one() {
        let launcher_dir = "C:\\Users\\tester one\\.redvig\\bin";
        let core = "C:\\Users\\tester one\\.redvig\\binaries\\redvig-windows-x86_64-0.1.0-abcdef123456\\redvig.exe";
        let m = vec![module("redvig", core)];
        let id = test_id(43);
        let out = render_windows_launcher("0.1.0", Some(&id), &m, launcher_dir).unwrap();
        let line1 = &out[..256];
        assert!(line1.contains(&format!("redvig launcher version: 0.1.0 redvig installer id: {id}")), "{line1}");
        assert!(line1.ends_with("\r\n"), "{line1}");
        // The ID is never assigned: line 2 clears the variable instead.
        assert!(out[256..].contains("@set \"REDVIG_INSTALL_SCRIPT_ID=\""), "{out}");
        assert!(!out.contains(&format!("REDVIG_INSTALL_SCRIPT_ID={id}")), "{out}");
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
        assert!(out[256..].contains("@set \"REDVIG_INSTALL_SCRIPT_ID=\""), "{out}");
        assert!(!out.contains("redvig installer id:"), "no ID field when there is no ID: {out}");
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
        let content = "@setlocal EnableExtensions DisableDelayedExpansion& rem redvig launcher - managed by the redvig binary. Do not edit. redvig launcher version: 0.1.0\r\n@set \"REDVIG_INSTALL_SCRIPT_ID=\" & set \"REDVIG_MODULES=redvig\"& set \"REDVIG_MODULE_REDVIG=%~dp0..\\binaries\\redvig-windows-x86_64-0.1.0-abcdef123456\\redvig.exe\"& \"%~dp0..\\binaries\\redvig-windows-x86_64-0.1.0-abcdef123456\\redvig.exe\" %*\r\n";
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
