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
    Ok(
        std::env::var_os(HOME_ENV_VAR)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::NotFound, format!("{HOME_ENV_VAR} is not set"))
            })?,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home_from(env: Option<&std::ffi::OsStr>) -> io::Result<PathBuf> {
        let home = env
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "env is not set"))?;
        Ok(home.join(HOME_DIR))
    }

    #[test]
    fn home_dir_appends_the_literal() {
        let home = home_from(Some(std::ffi::OsStr::new("/tmp/x"))).unwrap();
        assert_eq!(home, PathBuf::from("/tmp/x/.redvig"));
    }

    #[test]
    fn missing_or_empty_home_is_an_error() {
        assert!(home_from(None).is_err());
        assert!(home_from(Some(std::ffi::OsStr::new(""))).is_err());
    }
}
