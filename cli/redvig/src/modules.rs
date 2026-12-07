//! The modules the install hands to the binary: read from `REDVIG_MODULES`
//! and `REDVIG_MODULE_<ID>` (see specs/distribution/modules.md).

use std::path::PathBuf;

/// One module of the install, with its absolute path resolved from the
/// environment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleEntry {
    /// The module id, e.g. `redvig` or `jdk`.
    pub id: String,
    /// The absolute path of the module (the core's start script or the JDK
    /// home, per the module table).
    pub path: PathBuf,
}

/// Error listing the problem with the module environment. The message is
/// printed on stderr and the command exits non-zero.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleError(pub String);

impl std::fmt::Display for ModuleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ModuleError {}

/// The env var name for a module id (`redvig` → `REDVIG_MODULE_REDVIG`,
/// `some-module` → `REDVIG_MODULE_SOME_MODULE`).
pub fn env_var_name(id: &str) -> String {
    format!(
        "REDVIG_MODULE_{}",
        id.to_uppercase().replace('-', "_")
    )
}

/// A module id must match `[a-z][a-z0-9-]*` (modules.md).
fn is_valid_id(id: &str) -> bool {
    let mut chars = id.chars();
    match chars.next() {
        Some(c) if c.is_ascii_lowercase() => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// Read the module list from `REDVIG_MODULES` (and each `REDVIG_MODULE_<ID>`,
/// for the ids it lists) and validate it. `redvig` must be listed, and every
/// listed module's path must exist. Unlisted `REDVIG_MODULE_*` variables are
/// ignored. `get_var` reads one environment variable; pass a closure that
/// reads from the process environment, or a test's map.
pub fn load_modules(
    modules_raw: &str,
    get_var: impl Fn(&str) -> Option<String>,
) -> Result<Vec<ModuleEntry>, ModuleError> {
    if modules_raw.trim().is_empty() {
        return Err(ModuleError(
            "REDVIG_MODULES is empty (the release needs at least the 'redvig' module)".into(),
        ));
    }
    let mut entries = Vec::new();
    let mut seen: Vec<&str> = Vec::new();
    for id in modules_raw.split_whitespace() {
        if !is_valid_id(id) {
            return Err(ModuleError(format!(
                "invalid module id '{id}' in REDVIG_MODULES: ids must match [a-z][a-z0-9-]*"
            )));
        }
        if seen.contains(&id) {
            return Err(ModuleError(format!(
                "module id '{id}' is listed twice in REDVIG_MODULES"
            )));
        }
        seen.push(id);
        let var = env_var_name(id);
        let raw_path = get_var(&var).filter(|v| !v.trim().is_empty()).ok_or_else(|| {
            ModuleError(format!("REDVIG_MODULES lists '{id}' but {var} is not set"))
        })?;
        let path = PathBuf::from(raw_path.trim());
        if !path.is_absolute() {
            return Err(ModuleError(format!(
                "{var} must be an absolute path (got '{raw_path}')"
            )));
        }
        if !path.exists() {
            return Err(ModuleError(format!("{var} points at '{}' which does not exist", path.display())));
        }
        entries.push(ModuleEntry { id: id.to_string(), path });
    }
    if !seen.contains(&"redvig") {
        return Err(ModuleError(
            "REDVIG_MODULES must list the 'redvig' module (the core)".into(),
        ));
    }
    Ok(entries)
}

/// The id of the core module: the core always lives under `REDVIG_MODULE_REDVIG`.
pub fn core_entry(entries: &[ModuleEntry]) -> &ModuleEntry {
    // Not an expected error path: load_modules already rejects any list that
    // lacks 'redvig', so reaching this expect means a bug in load_modules,
    // not a user-facing failure.
    entries
        .iter()
        .find(|e| e.id == "redvig")
        .expect("the 'redvig' module is present")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn vars(entries: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: HashMap<String, String> = entries
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        move |name| map.get(name).cloned()
    }

    #[test]
    fn env_var_name_applies_the_rules() {
        assert_eq!(env_var_name("redvig"), "REDVIG_MODULE_REDVIG");
        assert_eq!(env_var_name("jdk"), "REDVIG_MODULE_JDK");
        assert_eq!(env_var_name("my-module"), "REDVIG_MODULE_MY_MODULE");
    }

    #[test]
    fn lists_core_in_order_and_ignores_unlisted_vars() {
        let tmp = tempdir_path("modules-ok");
        let core = tmp.join("redvig");
        let jdk = tmp.join("jdk");
        std::fs::create_dir_all(&core).unwrap();
        std::fs::create_dir_all(&jdk).unwrap();
        let entries = load_modules(
            "redvig jdk",
            vars(&[
                ("REDVIG_MODULE_REDVIG", core.to_str().unwrap()),
                ("REDVIG_MODULE_JDK", jdk.to_str().unwrap()),
                ("REDVIG_MODULE_IGNORED", "/does/not/exist"),
            ]),
        )
        .unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].id, "redvig");
        assert_eq!(entries[0].path, core);
        assert_eq!(entries[1].id, "jdk");
        assert_eq!(entries[1].path, jdk);
        std::fs::remove_dir_all(&tmp).ok();
    }

    #[test]
    fn missing_core_is_rejected() {
        let tmp = tempdir_path("modules-missing-core");
        let core = tmp.join("redvig");
        std::fs::create_dir_all(&core).unwrap();
        let err = load_modules(
            "jdk",
            vars(&[("REDVIG_MODULE_JDK", core.to_str().unwrap())]),
        )
        .unwrap_err();
        assert!(err.0.contains("must list the 'redvig' module"), "{err}");
        std::fs::remove_dir_all(&tmp).ok();
    }

    #[test]
    fn missing_path_var_is_rejected() {
        let err = load_modules("redvig", vars(&[])).unwrap_err();
        assert!(err.0.contains("REDVIG_MODULE_REDVIG is not set"), "{err}");
    }

    #[test]
    fn nonexistent_path_is_rejected() {
        // A unique absolute path we never create: absolute on every platform,
        // and guaranteed nonexistent.
        let path = tempdir_path("modules-nonexistent").join("redvig");
        let _ = std::fs::remove_dir_all(&path);
        let err = load_modules(
            "redvig",
            vars(&[("REDVIG_MODULE_REDVIG", path.to_str().unwrap())]),
        )
        .unwrap_err();
        assert!(
            err.0.contains("does not exist"),
            "{err}"
        );
    }

    #[test]
    fn relative_path_is_rejected() {
        let err = load_modules(
            "redvig",
            vars(&[("REDVIG_MODULE_REDVIG", "some/relative/path")]),
        )
        .unwrap_err();
        assert!(err.0.contains("absolute path"), "{err}");
    }

    #[test]
    fn invalid_id_is_rejected() {
        let err = load_modules("RedVig", vars(&[])).unwrap_err();
        assert!(err.0.contains("invalid module id"), "{err}");
    }

    fn tempdir_path(name: &str) -> PathBuf {
        let unique = format!("redvig-{name}-{}", std::process::id());
        std::env::temp_dir().join(unique)
    }
}
