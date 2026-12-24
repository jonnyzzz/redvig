//! The files that a test gets from Bazel.

use std::path::PathBuf;

use runfiles::Runfiles;

/// The paths in the environment variable `name`: rlocationpaths, separated by spaces. Resolved through the
/// runfiles library, because Windows has a manifest instead of a runfiles tree.
pub fn data_files(name: &str) -> Vec<PathBuf> {
    let raw = std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set: only Bazel sets this"));
    let repo = option_env!("REPOSITORY_NAME").expect("REPOSITORY_NAME is not set: only Bazel sets this");
    let r = Runfiles::create().expect("failed to locate Bazel runfiles");
    raw.split_whitespace()
        .map(|p| r.rlocation_from(p, repo).unwrap_or_else(|| panic!("failed to locate {p} in runfiles")))
        .collect()
}
