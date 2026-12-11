//! Thin wrapper around `installgen release-match` — the PR check from
//! specs/distribution/release-process.md § PR check. The test's own logic is the
//! generator's: it verifies the rendered scripts and compares the rendered
//! IDs with `dist/install/release/script-ids.txt` (or — when that file is
//! absent — only checks that no `*.sig` is committed without it).
//!
//! Env vars (Bazel only):
//!   RELEASE_MATCH_INSTALLGEN   rlocationpath of //cli:installgen
//!   RELEASE_MATCH_SCRIPTS      $(rlocationpaths :install_scripts), space-separated

use std::path::PathBuf;
use std::process::Command;

use runfiles::Runfiles;

fn resolve(r: &Runfiles, repo: &str, raw: &str) -> PathBuf {
    r.rlocation_from(raw, repo)
        .unwrap_or_else(|| panic!("failed to locate {raw} in runfiles"))
}

/// The release dir to hand to the generator: locate it in runfiles when the
/// release artifacts exist (publication commits); otherwise return an empty
/// scratch dir standing in for the pre-release state.
fn release_dir(r: &Runfiles, repo: &str) -> PathBuf {
    ["script-ids.txt", "install.sh.sig", "install.ps1.sig"]
        .iter()
        .find_map(|name| {
            let rel = format!("_main/dist/install/release/{name}");
            r.rlocation_from(&rel, repo)
                .filter(|p| p.is_file())
                .map(|abs| abs.parent().unwrap().to_path_buf())
        })
        .unwrap_or_else(|| {
            let dir = std::env::temp_dir().join(format!("release-match-empty-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("cannot create the empty release dir");
            dir
        })
}

#[test]
fn release_match() {
    let repo = option_env!("REPOSITORY_NAME").expect("REPOSITORY_NAME is not set: only Bazel sets this");
    let r = Runfiles::create().expect("failed to locate Bazel runfiles");

    let installgen = std::env::var("RELEASE_MATCH_INSTALLGEN").expect("RELEASE_MATCH_INSTALLGEN is not set: only Bazel sets this");
    let installgen_path = resolve(&r, repo, &installgen);

    let scripts_raw = std::env::var("RELEASE_MATCH_SCRIPTS").expect("RELEASE_MATCH_SCRIPTS is not set: only Bazel sets this");
    let mut sh = None;
    let mut ps = None;
    for raw in scripts_raw.split(' ').filter(|s| !s.trim().is_empty()) {
        let path = resolve(&r, repo, raw);
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        match name.as_str() {
            "install.sh" => sh = Some(path),
            "install.ps1" => ps = Some(path),
            other => panic!("unexpected rendered script {other} (expected install.sh or install.ps1)"),
        }
    }
    let sh = sh.unwrap_or_else(|| panic!("install.sh not among the rendered scripts"));
    let ps = ps.unwrap_or_else(|| panic!("install.ps1 not among the rendered scripts"));

    let release_dir = release_dir(&r, repo);

    let status = Command::new(installgen_path)
        .arg("release-match")
        .arg("--sh")
        .arg(sh)
        .arg("--ps")
        .arg(ps)
        .arg("--release-dir")
        .arg(release_dir)
        .status()
        .expect("failed to run installgen release-match");
    assert!(
        status.success(),
        "installgen release-match failed (exit {:?}) — see its output above; the rendered scripts drifted from dist/install/release/script-ids.txt (see specs/distribution/release-process.md § PR check)",
        status.code()
    );
}
