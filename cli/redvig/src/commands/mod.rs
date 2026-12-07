use crate::version;

const USAGE: &str = "\
redvig — static tools to boost AI coding

Usage:
  redvig [OPTIONS]

Options:
  --version    Print the redvig version
  -h, --help   Print usage
";

pub fn dispatch(args: &[String]) -> (i32, String, String) {
    match args.first().map(String::as_str) {
        None => (2, String::new(), USAGE.to_string()),
        Some("--help" | "-h") => (0, USAGE.to_string(), String::new()),
        Some("--version") => (0, version::value().to_string(), String::new()),
        Some(command) => (
            2,
            String::new(),
            format!("error: unknown command '{command}'\n\n{USAGE}"),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(s: &str) -> Vec<String> {
        s.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn no_args_prints_usage_on_stderr_and_exits_2() {
        let (code, out, err) = dispatch(&[]);
        assert_eq!(code, 2);
        assert!(out.is_empty());
        assert!(err.contains("Usage:"));
    }

    #[test]
    fn help_prints_usage_on_stdout_and_exits_0() {
        let (code, out, err) = dispatch(&args("--help"));
        assert_eq!(code, 0);
        assert!(out.contains("Usage:"));
        assert!(err.is_empty());

        let (code, out, err) = dispatch(&args("-h"));
        assert_eq!(code, 0);
        assert!(out.contains("Usage:"));
        assert!(err.is_empty());
    }

    #[test]
    fn version_prints_exactly_the_version_file() {
        let (code, out, err) = dispatch(&args("--version"));
        assert_eq!(code, 0);
        let expected = include_str!("../../../VERSION");
        assert_eq!(out, expected);
        assert!(err.is_empty());
    }

    #[test]
    fn unknown_command_errors_with_usage_on_stderr_and_exits_2() {
        let (code, out, err) = dispatch(&args("bogus"));
        assert_eq!(code, 2);
        assert!(out.is_empty());
        assert!(err.contains("error: unknown command 'bogus'"));
        assert!(err.contains("Usage:"));
    }
}
