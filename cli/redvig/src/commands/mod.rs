use crate::version;

const USAGE: &str = "\
redvig — static tools to boost AI coding

Usage: redvig <command>

Commands:
  --version, -V   Print the version on stdout
  --help, -h      Print this usage text on stdout
  help            Print this usage text on stdout

Exit codes:
  0  success
  2  usage error (unknown command, bad arguments)
";

pub fn dispatch(args: &[String]) -> (i32, String, String) {
    let mut iter = args.iter();
    let Some(cmd) = iter.next() else {
        return (2, String::new(), USAGE.to_string());
    };
    let rest: Vec<&str> = iter.map(String::as_str).collect();
    match cmd.as_str() {
        "--help" | "-h" | "help" => {
            if rest.is_empty() {
                (0, USAGE.to_string(), String::new())
            } else {
                usage_error_with_extra(cmd, &rest)
            }
        }
        "--version" | "-V" => {
            if rest.is_empty() {
                (0, version::value().to_string(), String::new())
            } else {
                usage_error_with_extra(cmd, &rest)
            }
        }
        _ => (
            2,
            String::new(),
            format!("error: unknown command '{cmd}'\n\n{USAGE}"),
        ),
    }
}

fn usage_error_with_extra(cmd: &str, extra: &[&str]) -> (i32, String, String) {
    let extra = extra.join(" ");
    (
        2,
        String::new(),
        format!("error: unexpected argument '{extra}' after {cmd}\n\n{USAGE}"),
    )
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
        assert!(err.contains("Exit codes:"));
    }

    #[test]
    fn help_prints_usage_on_stdout_and_exits_0() {
        for flag in ["--help", "-h", "help"] {
            let (code, out, err) = dispatch(&args(flag));
            assert_eq!(code, 0, "{flag} should exit 0");
            assert!(out.contains("Usage:"), "{flag} should print usage on stdout");
            assert!(out.contains("Commands:") || out.contains("  --version"), "usage should list the commands");
            assert!(out.contains("Exit codes:"), "usage should list the exit codes");
            assert!(err.is_empty(), "{flag} should not print to stderr");
        }
    }

    #[test]
    fn version_prints_exactly_the_version_file() {
        let expected = include_str!("../../../VERSION");
        assert_eq!(version::value(), expected);
        let (code, out, err) = dispatch(&args("--version"));
        assert_eq!(code, 0);
        assert_eq!(out, expected);
        assert!(err.is_empty());
    }

    #[test]
    fn short_v_prints_exactly_the_version_file() {
        let expected = include_str!("../../../VERSION");
        let (code, out, err) = dispatch(&args("-V"));
        assert_eq!(code, 0);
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

    #[test]
    fn extra_args_after_version_exit_2_with_usage_on_stderr() {
        for flag in ["--version", "-V"] {
            let (code, out, err) = dispatch(&args(&format!("{flag} extra")));
            assert_eq!(code, 2, "{flag} extra should exit 2");
            assert!(out.is_empty());
            assert!(err.contains("unexpected argument"));
            assert!(err.contains("extra"));
            assert!(err.contains("Usage:"));
        }
    }

    #[test]
    fn extra_args_after_help_exit_2_with_usage_on_stderr() {
        for flag in ["--help", "-h", "help"] {
            let (code, out, err) = dispatch(&args(&format!("{flag} extra")));
            assert_eq!(code, 2, "{flag} extra should exit 2");
            assert!(out.is_empty());
            assert!(err.contains("unexpected argument"));
            assert!(err.contains("Usage:"));
        }
    }

    #[test]
    fn help_alone_ignores_extra_command_words_as_usage_error() {
        let (code, out, err) = dispatch(&args("help bogus"));
        assert_eq!(code, 2);
        assert!(out.is_empty());
        assert!(err.contains("unexpected argument"));
        assert!(err.contains("bogus"));
    }

    #[test]
    fn bare_version_is_a_success() {
        let (code, out, err) = dispatch(&args("--version"));
        assert_eq!(code, 0, "a bare --version is not a usage error");
        assert!(err.is_empty());
        assert!(!out.is_empty());
    }
}
