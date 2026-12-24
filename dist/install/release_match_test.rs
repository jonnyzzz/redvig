//! Thin wrapper around `installgen release-match` — the PR check from
//! specs/distribution/release-process.md § PR check. The test's own logic is the
//! generator's: it verifies the rendered scripts and compares the rendered
//! IDs with `dist/install/release/script-ids.txt` and requires both signatures
//! (or, before the first release, only checks that no `*.sig` is committed).
//! The signatures themselves are verified with the core and its built-in keys.
//!
//! Env vars (Bazel only):
//!   RELEASE_MATCH_INSTALLGEN   rlocationpath of //cli:installgen
//!   RELEASE_MATCH_REDVIG       rlocationpath of //cli:redvig
//!   RELEASE_MATCH_SCRIPTS      $(rlocationpaths :install_scripts), space-separated

use std::path::{Path, PathBuf};
use std::process::Command;

use runfiles::Runfiles;

fn resolve(r: &Runfiles, repo: &str, raw: &str) -> PathBuf {
    r.rlocation_from(raw, repo)
        .unwrap_or_else(|| panic!("failed to locate {raw} in runfiles"))
}

/// The release dir to hand to the generator: locate it in runfiles when the
/// release artifacts exist; before the first release return an empty
/// scratch dir standing in for the pre-release state.
fn release_dir(r: &Runfiles, repo: &str) -> PathBuf {
    ["version.txt", "script-ids.txt", "install.sh.sig", "install.ps1.sig"]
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

/// The rendered install.sh and install.ps1.
fn scripts(r: &Runfiles, repo: &str) -> (PathBuf, PathBuf) {
    let scripts_raw = std::env::var("RELEASE_MATCH_SCRIPTS").expect("RELEASE_MATCH_SCRIPTS is not set: only Bazel sets this");
    let mut sh = None;
    let mut ps = None;
    for raw in scripts_raw.split(' ').filter(|s| !s.trim().is_empty()) {
        let path = resolve(r, repo, raw);
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        match name.as_str() {
            "install.sh" => sh = Some(path),
            "install.ps1" => ps = Some(path),
            other => panic!("unexpected rendered script {other} (expected install.sh or install.ps1)"),
        }
    }
    (
        sh.unwrap_or_else(|| panic!("install.sh not among the rendered scripts")),
        ps.unwrap_or_else(|| panic!("install.ps1 not among the rendered scripts")),
    )
}

#[test]
fn release_match() {
    let repo = option_env!("REPOSITORY_NAME").expect("REPOSITORY_NAME is not set: only Bazel sets this");
    let r = Runfiles::create().expect("failed to locate Bazel runfiles");

    let installgen = std::env::var("RELEASE_MATCH_INSTALLGEN").expect("RELEASE_MATCH_INSTALLGEN is not set: only Bazel sets this");
    let installgen_path = resolve(&r, repo, &installgen);

    let (sh, ps) = scripts(&r, repo);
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

#[test]
fn signatures_verify_and_a_mismatch_is_rejected() {
    let repo = option_env!("REPOSITORY_NAME").expect("REPOSITORY_NAME is not set: only Bazel sets this");
    let r = Runfiles::create().expect("failed to locate Bazel runfiles");
    let release = release_dir(&r, repo);
    if !release.join("version.txt").is_file() {
        return; // before the first release nothing is signed
    }
    let redvig = std::env::var("RELEASE_MATCH_REDVIG").expect("RELEASE_MATCH_REDVIG is not set: only Bazel sets this");
    let redvig = resolve(&r, repo, &redvig);
    let (sh, ps) = scripts(&r, repo);

    let dir = std::env::temp_dir().join(format!("release-match-sig-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // The verifier reads FILE.sig beside FILE, so each case puts the two together.
    let verifies = |script: &Path, signature: &str| {
        let file = dir.join(script.file_name().unwrap());
        std::fs::write(&file, std::fs::read(script).unwrap()).unwrap();
        std::fs::write(format!("{}.sig", file.display()), std::fs::read(release.join(signature)).unwrap()).unwrap();
        Command::new(&redvig).arg("verify-script").arg(&file).status().expect("failed to run redvig").success()
    };
    assert!(verifies(&sh, "install.sh.sig"), "install.sh.sig does not verify");
    assert!(verifies(&ps, "install.ps1.sig"), "install.ps1.sig does not verify");
    assert!(!verifies(&sh, "install.ps1.sig"), "install.sh was accepted with the signature of install.ps1");
    assert!(!verifies(&ps, "install.sh.sig"), "install.ps1 was accepted with the signature of install.sh");
    let _ = std::fs::remove_dir_all(&dir);
}
