//! The effective build version (specs/cli/rust.md, issue #8).
//!
//! Bazel provides `REDVIG_VERSION` and `REDVIG_RELEASE` at compile time via
//! `rustc_env_files` (the `//cli:effective_version` rule, see
//! `cli/version.bzl`). A plain `cargo build`/`cargo test` (no Bazel) has no
//! such file, so the fallback derives `<major>-dev` from `cli/VERSION` with
//! release eligibility false — matching the dev build spec.

const VERSION_FILE: &str = include_str!("../../VERSION");

fn fallback() -> String {
    let major = VERSION_FILE.trim();
    format!("{major}-dev")
}

/// The effective version, exactly as it is printed by `--version` and as
/// written into `//cli:effective_version`.
pub(crate) fn version() -> String {
    match option_env!("REDVIG_VERSION") {
        Some(v) if !v.trim().is_empty() => v.to_string(),
        _ => fallback(),
    }
}

/// Release eligibility, independent of the version label. True only in a
/// build with `--//cli:release` (an explicit build input). Only such a build updates itself.
#[cfg_attr(feature = "update-fixture", allow(dead_code))]
pub(crate) fn is_release_build() -> bool {
    matches!(option_env!("REDVIG_RELEASE"), Some(v) if v == "1")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dev_fallback_format_matches_the_base_major() {
        let expected = format!("{}-dev", VERSION_FILE.trim());
        assert_eq!(version(), expected);
        assert!(!version().ends_with('\n'), "--version output must not add a trailing newline");
    }

    #[test]
    fn dev_fallback_is_not_a_release() {
        assert!(!is_release_build());
    }
}
