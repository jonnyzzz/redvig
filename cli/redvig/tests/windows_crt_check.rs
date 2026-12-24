//! Windows static C runtime check (specs/cli/rust.md, § Targets).
//!
//! A Windows `redvig.exe` must not import the redistributable Visual C++ C
//! runtime (`vcruntime*.dll`, `msvcp*.dll`, `api-ms-win-crt-*.dll`): the build
//! uses `-C target-feature=+crt-static`, and this test reads the built binary's
//! PE import table to verify it. Bazel runs this test only on Windows hosts
//! (`target_compatible_with` in cli/BUILD.bazel); cargo builds it everywhere
//! but the test itself is gated to Windows.

use std::path::PathBuf;

#[cfg(target_os = "windows")]
mod pe;

#[cfg(target_os = "windows")]
fn binary_path() -> PathBuf {
    // Bazel: REDVIG_BIN is an rlocationpath for the :redvig binary. Resolve it
    // through the rules_rust runfiles library, which handles Windows runfiles
    // layouts, .exe artifact names and forward-slash paths.
    if let Ok(p) = std::env::var("REDVIG_BIN") {
        let repo = option_env!("REPOSITORY_NAME")
            .expect("REPOSITORY_NAME is not set: REDVIG_BIN is only set by Bazel");
        let r = runfiles::Runfiles::create().expect("failed to locate Bazel runfiles");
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

#[cfg(target_os = "windows")]
#[test]
fn redvig_exe_does_not_import_redistributable_crt() {
    let bytes = std::fs::read(binary_path()).expect("read the redvig binary");
    let imports = pe::dll_names(&bytes).expect("parse the PE import table of the redvig binary");
    // Every Windows program imports it: a list without it was read wrongly.
    assert!(imports.iter().any(|n| n.eq_ignore_ascii_case("kernel32.dll")), "no KERNEL32.dll in {imports:?}");
    let bad: Vec<&str> = imports
        .iter()
        .map(String::as_str)
        .filter(|n| pe::is_redistributable_crt(n))
        .collect();
    assert!(
        bad.is_empty(),
        "redvig.exe imports the redistributable C runtime (link statically with -C target-feature=+crt-static): {}",
        bad.join(", ")
    );
}
