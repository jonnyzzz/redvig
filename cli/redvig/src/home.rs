//! The single source of truth for the redvig home directory.

use std::io;
use std::path::PathBuf;

#[cfg(unix)]
const HOME_ENV_VAR: &str = "HOME";
#[cfg(windows)]
const HOME_ENV_VAR: &str = "USERPROFILE";

/// The name of the redvig home directory below the user's home (`~/.redvig` or
/// `%USERPROFILE%\.redvig`). This literal appears here and nowhere else —
/// every caller derives the home path through [`user_home_dir`] and the
/// [`HOME_DIR`] constant below.
pub const HOME_DIR: &str = ".redvig";

/// The user's home directory (`$HOME` / `%USERPROFILE%`).
pub fn user_home_dir() -> io::Result<PathBuf> {
    home_from_env(std::env::var_os(HOME_ENV_VAR))
}

/// The pure core of [`user_home_dir`]: a raw env value in, the raw user home
/// out. Missing or empty values are an error. Callers join [`HOME_DIR`].
pub(crate) fn home_from_env(raw: Option<std::ffi::OsString>) -> io::Result<PathBuf> {
    raw.filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("{HOME_ENV_VAR} is not set")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_from_env_parses_the_value() {
        let home = home_from_env(Some(std::ffi::OsStr::new("/tmp/x").into())).unwrap();
        assert_eq!(home, PathBuf::from("/tmp/x"));
    }

    #[test]
    fn home_from_env_rejects_missing_and_empty() {
        assert!(home_from_env(None).is_err());
        assert!(home_from_env(Some(std::ffi::OsStr::new("").into())).is_err());
    }

    #[test]
    fn redvig_home_joins_the_literal() {
        // The literal lives exactly here: callers join it to the raw home.
        let home = home_from_env(Some(std::ffi::OsStr::new("/tmp/x").into())).unwrap();
        assert_eq!(home.join(HOME_DIR), PathBuf::from("/tmp/x/.redvig"));
    }

    #[test]
    fn user_home_dir_agrees_with_the_environment() {
        // The real function reads the same env the integration tests drive.
        let out = user_home_dir();
        if let Some(raw) = std::env::var_os(HOME_ENV_VAR) {
            if !raw.is_empty() {
                assert_eq!(out.unwrap(), PathBuf::from(raw));
                return;
            }
        }
        assert!(out.is_err());
    }
}
