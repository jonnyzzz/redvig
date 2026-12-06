const VERSION: &str = include_str!("../../VERSION");

pub(crate) fn value() -> &'static str {
    VERSION
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_matches_repo_version_file() {
        let expected = include_str!("../../VERSION");
        assert_eq!(value(), expected);
    }
}
