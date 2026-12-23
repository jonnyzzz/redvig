//! PATH linking on macOS and Linux (binary-contract §2, POSIX branch):
//! symlink the launcher into a writable `$HOME` directory on `PATH`, or add
//! the marker-guarded profile block. Path problems are warnings, never
//! failures.

// Copyright 2025-2026 Eugene Petrenko (mcp@jonnyzzz.com); Copyright 2025-2026 JetBrains.
// Use of this source code is governed by the Apache 2.0 license.
// Adapted from mcp-steroid's BinLauncher.kt (Apache-2.0) — modified for the Rust core.

use std::path::{Component, Path, PathBuf};

#[cfg(unix)]
use std::os::unix::fs::symlink;

/// What the PATH step did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PathOutcome {
    /// Whether the PATH linking changed anything (symlink created or
    /// replaced, or profile block written).
    pub changed: bool,
    /// Whether the PATH change required a new terminal (a profile edit). The
    /// symlink case lives in an already-on-PATH directory, so it needs none.
    pub new_terminal: bool,
    /// Human-readable lines; printed on stderr.
    pub messages: Vec<String>,
}

const PROFILE_MARKER: &str = "# >>> redvig >>>";

/// The marker-guarded block. The home literal comes from the single
/// definition in `home.rs`, so the block's path is `$HOME/<HOME_DIR>/bin`.
pub fn profile_block() -> String {
    format!(
        "# >>> redvig >>>\nexport PATH=\"$HOME/{}/bin:$PATH\"\n# <<< redvig <<<\n",
        crate::home::HOME_DIR
    )
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProfileChoice {
    File(PathBuf),
    Print,
}

/// The profile file the block goes to (or "print the line to add" for
/// shells we do not know). Pure function of its arguments except for the
/// existence probe on the three bash candidates (which is part of the rule).
pub fn profile_file(shell: Option<&str>, zdotdir: Option<&Path>, home: &Path, is_macos: bool) -> ProfileChoice {
    let basename = shell.map(shell_basename);
    match basename {
        Some("zsh") => ProfileChoice::File(
            zdotdir
                .map(|d| d.join(".zprofile"))
                .unwrap_or_else(|| home.join(".zprofile")),
        ),
        Some("bash") => {
            for candidate in [".bash_profile", ".bash_login", ".profile"] {
                let p = home.join(candidate);
                if p.exists() {
                    return ProfileChoice::File(p);
                }
            }
            if is_macos {
                ProfileChoice::File(home.join(".bash_profile"))
            } else {
                ProfileChoice::File(home.join(".profile"))
            }
        }
        _ => ProfileChoice::Print,
    }
}

fn shell_basename(shell: &str) -> &str {
    let trimmed = shell.trim_end_matches('/');
    trimmed.rsplit('/').next().unwrap_or(trimmed)
}

/// Link the launcher onto `PATH` (POSIX), idempotently. `bin_dir` is the
/// absolute `<home>/bin`; `launcher` is the POSIX launcher path (the
/// symlink target); `home` is the resolved `<home>` directory.
pub fn ensure_path(
    home: &Path,
    bin_dir: &Path,
    launcher: &Path,
    path_entries: &[String],
    shell: Option<&str>,
    zdotdir: Option<&Path>,
    is_macos: bool,
) -> PathOutcome {
    let home_abs = normalize_lexically(home);
    let bin_dir_abs = normalize_lexically(bin_dir);
    let launcher_abs = normalize_lexically(launcher);
    // The redvig home directory: the only place a "ours" symlink may point.
    let redvig_home_abs = normalize_lexically(&home.join(crate::home::HOME_DIR));

    // Already on PATH? Nothing to do.
    for entry in path_entries {
        if normalize_lexically(Path::new(entry)) == bin_dir_abs {
            return PathOutcome::default();
        }
    }

    // Symlink step: the first writable $HOME-based PATH directory.
    let mut messages: Vec<String> = Vec::new();
    for entry in path_entries {
        let dir = normalize_lexically(Path::new(entry));
        if dir == bin_dir_abs {
            continue; // never self-link
        }
        if !dir.starts_with(&home_abs) {
            continue; // only directories under $HOME
        }
        if dir == home_abs {
            continue; // $HOME itself is not a bin dir
        }
        if !dir.is_dir() || !is_writable(&dir) {
            continue;
        }
        let link = dir.join("redvig");
        let is_symlink = link
            .symlink_metadata()
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false);
        let link_exists = link.exists() || link.symlink_metadata().is_ok();
        if link_exists {
            if is_symlink {
                if let Ok(target) = std::fs::read_link(&link) {
                    let resolved = resolve_symlink(&link, &target);
                    // Replace only a symlink that points into ~/.redvig;
                    // anything else is a different tool's file, left alone.
                    if resolved.starts_with(&redvig_home_abs) {
                        // Already our symlink: replace when stale, else done.
                        if resolved == launcher_abs {
                            return PathOutcome { messages, ..PathOutcome::default() }; // already linked correctly
                        }
                        if let Err(e) = std::fs::remove_file(&link).and_then(|()| symlink(&launcher_abs, &link)) {
                            messages.push(format!("could not replace symlink {}: {e}", link.display()));
                            continue;
                        }
                        // The symlink lives in an already-on-PATH directory.
                        return PathOutcome { changed: true, messages: Vec::new(), ..PathOutcome::default() };
                    }
                    // A symlink pointing outside ~/.redvig is foreign: leave it.
                    messages.push(format!("left the foreign symlink `{}` in place", link.display()));
                    let mut profile = profile_block_step(home, shell, zdotdir, is_macos);
                    messages.append(&mut profile.messages);
                    return PathOutcome { changed: profile.changed, new_terminal: profile.new_terminal, messages };
                }
            }
            // A real file named `redvig`: leave it, fall through to step 3.
            messages.push(format!("left the existing file `{}` in place", link.display()));
            let mut profile = profile_block_step(home, shell, zdotdir, is_macos);
            messages.append(&mut profile.messages);
            return PathOutcome { changed: profile.changed, new_terminal: profile.new_terminal, messages };
        }
        match symlink(&launcher_abs, &link) {
            Ok(()) => {
                // The symlink lives in an already-on-PATH directory.
                return PathOutcome {
                    changed: true,
                    ..PathOutcome::default()
                }
            }
            Err(e) => {
                messages.push(format!("could not symlink {}: {e}", link.display()));
                // try the next PATH directory
                continue;
            }
        }
    }

    // No writable $HOME dir on PATH (or none created the symlink above):
    // the profile-block step takes over. Keep the messages from the scan.
    let mut profile = profile_block_step(home, shell, zdotdir, is_macos);
    let mut messages2 = messages;
    messages2.append(&mut profile.messages);
    PathOutcome { changed: profile.changed, new_terminal: profile.new_terminal, messages: messages2 }
}

/// The profile-block step.
fn profile_block_step(home: &Path, shell: Option<&str>, zdotdir: Option<&Path>, is_macos: bool) -> PathOutcome {
    let mut outcome = PathOutcome::default();
    match profile_file(shell, zdotdir, home, is_macos) {
        ProfileChoice::Print => {
            let line = format!("export PATH=\"$HOME/{}/bin:$PATH\"", crate::home::HOME_DIR);
            outcome.messages.push(format!("no writable directory under $HOME on PATH; add the following line to your shell profile:\n  {line}"));
        }
        ProfileChoice::File(profile) => {
            let block = profile_block();
            let existing = match std::fs::read_to_string(&profile) {
                Ok(s) => s,
                Err(e) => {
                    if e.kind() == std::io::ErrorKind::NotFound {
                        String::new() // the file does not exist yet
                    } else {
                        // Unreadable profile: keep it, report, never overwrite
                        // the user's existing content.
                        outcome.messages.push(format!("could not read profile {}: {e}; leaving it untouched", profile.display()));
                        return outcome;
                    }
                }
            };
            if existing.contains(PROFILE_MARKER) {
                return outcome; // idempotent
            }
            let mut content = existing;
            if !content.is_empty() && !content.ends_with('\n') {
                content.push('\n');
            }
            content.push_str(&block);
            match std::fs::create_dir_all(profile.parent().unwrap_or(home))
                .and_then(|()| std::fs::write(&profile, content))
            {
                Ok(()) => {
                    outcome.changed = true;
                    // Altering the profile needs a new terminal to pick up PATH.
                    outcome.new_terminal = true;
                    outcome.messages.push(format!("added PATH block to {}", profile.display()));
                }
                Err(e) => outcome.messages.push(format!("could not write PATH block to {}: {e}", profile.display())),
            }
        }
    }
    outcome
}

/// Lexical normalization that does not touch the filesystem (no
/// canonicalize), so paths that do not exist yet are handled.
pub fn normalize_lexically(path: &Path) -> PathBuf {
    let mut cur = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                cur.pop();
            }
            Component::RootDir => {
                cur.push(std::path::MAIN_SEPARATOR_STR);
            }
            Component::Prefix(p) => {
                cur.push(p.as_os_str());
            }
            Component::Normal(seg) => cur.push(seg),
        }
    }
    cur
}

/// Read-only write probe: create a unique temp file in the directory.
fn is_writable(path: &Path) -> bool {
    let probe = path.join(".redvig-write-probe");
    let _ = std::fs::remove_file(&probe);
    match std::fs::OpenOptions::new().write(true).create_new(true).open(&probe) {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

fn resolve_symlink(link: &Path, target: &Path) -> PathBuf {
    if target.is_absolute() {
        normalize_lexically(target)
    } else {
        let parent = link.parent().unwrap_or_else(|| Path::new("."));
        normalize_lexically(&parent.join(target))
    }
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    static NEXT_TEMP_DIR: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    fn temp_dir(name: &str) -> PathBuf {
        let unique = format!(
            "redvig-path-test-{name}-{}-{}-{}",
            std::process::id(),
            next_temp_dir(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        );
        let dir = std::env::temp_dir().join(unique);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn home_setup() -> (PathBuf, PathBuf) {
        let home = temp_dir("setup");
        let bin = home.join(".redvig/bin");
        fs::create_dir_all(&bin).unwrap();
        (home, bin)
    }

    fn launcher_path(_home: &Path, bin: &Path) -> PathBuf {
        bin.join("redvig")
    }

    fn next_temp_dir() -> u64 {
        NEXT_TEMP_DIR.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    }

    #[test]
    fn symlink_created_in_first_writable_home_dir() {
        let (home, bin) = home_setup();
        let launcher = launcher_path(&home, &bin);
        fs::write(&launcher, "#!/bin/sh\n").unwrap();
        fs::set_permissions(&launcher, fs::Permissions::from_mode(0o755)).unwrap();
        let localbin = home.join(".local/bin");
        fs::create_dir_all(&localbin).unwrap();
        let path_entries = vec![localbin.to_string_lossy().to_string(), home.join("bin").to_string_lossy().to_string()];
        let out = ensure_path(&home, &bin, &launcher, &path_entries, None, None, false);
        assert!(out.changed);
        assert_eq!(fs::read_link(localbin.join("redvig")).unwrap(), launcher);
        // Idempotent second run: no change, no warning.
        let out2 = ensure_path(&home, &bin, &launcher, &path_entries, None, None, false);
        assert!(!out2.changed);
        assert!(out2.messages.is_empty());
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn foreign_file_left_alone_and_profile_block_written() {
        let (home, bin) = home_setup();
        let launcher = launcher_path(&home, &bin);
        fs::write(&launcher, "#!/bin/sh\n").unwrap();
        let localbin = home.join(".local/bin");
        fs::create_dir_all(&localbin).unwrap();
        let foreign = localbin.join("redvig");
        fs::write(&foreign, "not ours\n").unwrap();
        let path_entries = vec![localbin.to_string_lossy().to_string()];
        // bash with no existing profile files -> ~/.profile (not macOS)
        let out = ensure_path(&home, &bin, &launcher, &path_entries, Some("/bin/bash"), None, false);
        assert!(out.changed, "bash profile block should be added: {out:?}");
        assert!(fs::read_to_string(&foreign).unwrap() == "not ours\n");
        let profile = fs::read_to_string(home.join(".profile")).unwrap();
        assert!(profile.contains("# >>> redvig >>>"));
        assert!(profile.contains("export PATH=\"$HOME/.redvig/bin:$PATH\""));
        assert!(profile.contains("# <<< redvig <<<"));
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn profile_block_is_idempotent_and_preserves_existing_content() {
        let (home, bin) = home_setup();
        let launcher = launcher_path(&home, &bin);
        fs::write(&launcher, "#!/bin/sh\n").unwrap();
        let profile = home.join(".profile");
        let before = "echo hi\n";
        fs::write(&profile, before).unwrap();
        let path_entries: Vec<String> = vec![];
        let out1 = ensure_path(&home, &bin, &launcher, &path_entries, Some("/bin/bash"), None, false);
        assert!(out1.changed);
        let after1 = fs::read_to_string(&profile).unwrap();
        assert!(after1.starts_with(before));
        assert_eq!(after1.matches("# >>> redvig >>>").count(), 1);
        let out2 = ensure_path(&home, &bin, &launcher, &path_entries, Some("/bin/bash"), None, false);
        assert!(!out2.changed);
        assert_eq!(fs::read_to_string(&profile).unwrap(), after1);
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn foreign_symlink_under_home_is_left_alone_and_profile_block_runs() {
        // A symlink in a $HOME PATH dir pointing at a file under $HOME but
        // outside ~/.redvig is not ours: leave it and fall through to the
        // profile-block step (binary-contract §2, POSIX branch).
        let (home, bin) = home_setup();
        let launcher = launcher_path(&home, &bin);
        fs::write(&launcher, "#!/bin/sh\n").unwrap();
        let localbin = home.join(".local/bin");
        fs::create_dir_all(&localbin).unwrap();
        let foreign = home.join("binaries/old/redvig");
        fs::create_dir_all(foreign.parent().unwrap()).unwrap();
        fs::write(&foreign, "foreign\n").unwrap();
        symlink(&foreign, localbin.join("redvig")).unwrap();
        let path_entries = vec![localbin.to_string_lossy().to_string()];
        let out = ensure_path(&home, &bin, &launcher, &path_entries, Some("/bin/bash"), None, false);
        // The foreign symlink is left in place; the profile block runs.
        assert_eq!(fs::read_link(localbin.join("redvig")).unwrap(), foreign);
        assert!(out.changed, "profile block should be added: {out:?}");
        let profile = fs::read_to_string(home.join(".profile")).unwrap();
        assert!(profile.contains("# >>> redvig >>>"));
        fs::remove_dir_all(&home).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn unreadable_profile_is_kept_and_reported() {
        use std::os::unix::fs::PermissionsExt;
        let (home, bin) = home_setup();
        let launcher = launcher_path(&home, &bin);
        fs::write(&launcher, "#!/bin/sh\n").unwrap();
        let profile = home.join(".profile");
        fs::write(&profile, "echo hi\n").unwrap();
        fs::set_permissions(&profile, fs::Permissions::from_mode(0o000)).unwrap();
        let path_entries: Vec<String> = vec![];
        let out = ensure_path(&home, &bin, &launcher, &path_entries, Some("/bin/bash"), None, false);
        // The file is left untouched (unreadable or not), and a message is shown.
        fs::set_permissions(&profile, fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(fs::read_to_string(&profile).unwrap(), "echo hi\n");
        let msg = out.messages.join("\n");
        assert!(msg.contains("could not read profile"), "{msg}");
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn stale_own_symlink_is_replaced() {
        let (home, bin) = home_setup();
        let launcher = launcher_path(&home, &bin);
        fs::write(&launcher, "#!/bin/sh\n").unwrap();
        let localbin = home.join(".local/bin");
        fs::create_dir_all(&localbin).unwrap();
        let stale = home.join(".redvig/binaries/old/redvig");
        fs::create_dir_all(stale.parent().unwrap()).unwrap();
        symlink(&stale, localbin.join("redvig")).unwrap();
        let path_entries = vec![localbin.to_string_lossy().to_string()];
        let out = ensure_path(&home, &bin, &launcher, &path_entries, None, None, false);
        assert!(out.changed);
        assert_eq!(fs::read_link(localbin.join("redvig")).unwrap(), launcher);
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn bin_already_on_path_is_a_noop() {
        let (home, bin) = home_setup();
        let launcher = launcher_path(&home, &bin);
        fs::write(&launcher, "#!/bin/sh\n").unwrap();
        fs::set_permissions(&launcher, fs::Permissions::from_mode(0o755)).unwrap();
        let out = ensure_path(&home, &bin, &launcher, &[bin.to_string_lossy().to_string()], Some("/bin/zsh"), None, false);
        assert!(!out.changed);
        assert!(out.messages.is_empty());
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn other_shell_prints_line_and_changes_nothing() {
        let (home, bin) = home_setup();
        let launcher = launcher_path(&home, &bin);
        fs::write(&launcher, "#!/bin/sh\n").unwrap();
        let path_entries = vec![];
        let out = ensure_path(&home, &bin, &launcher, &path_entries, Some("/bin/fish"), None, false);
        assert!(!out.changed);
        let msg = out.messages.join("\n");
        assert!(msg.contains("export PATH=\"$HOME/.redvig/bin:$PATH\""), "{msg}");
        assert!(!home.join(".fish").exists());
        fs::remove_dir_all(&home).unwrap();
    }

}
