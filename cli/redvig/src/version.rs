const VERSION: &str = include_str!("../../VERSION");

pub(crate) fn value() -> &'static str {
    VERSION
}
