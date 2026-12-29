//! Command dispatch for `redvig` (specs/cli/README.md). Stdout carries the
//! payload of a command (`--version`, `--help`); every other message is on
//! stderr. Exit codes: 0 success, 1 runtime failure, 2 usage error.

mod install;
mod mcp;
mod plugin;

#[cfg(windows)]
pub use install::system_cmd_exe;

use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;

use crate::home;
use crate::telemetry::{NOTICE, Usage};
use crate::tools;
use crate::version;

const USAGE: &str = "\
redvig — static tools to boost AI coding

Usage:
  redvig --version          print the redvig version
  redvig --help             print this usage (also: redvig help)
  redvig mcp                run the MCP server over stdio
  redvig install redvig     install the launcher and link it onto PATH
  redvig install claude     put the redvig plugin into Claude Code; also: codex
  redvig uninstall claude   remove that plugin; also: codex
  redvig telemetry [on|off] say or change whether redvig sends usage statistics
  redvig verify-script FILE check a release install script and its FILE.sig

Search and view (redvig COMMAND --help lists the options; rg and those from outline to code are MCP tools too):
  redvig rg PATTERN         search file contents, as ripgrep, from the index
  redvig grep PATTERN FILE  search file contents, as grep, from the index
  redvig find PATH          find files and directories
  redvig ls|cat|head|tail   list a directory, print files or parts of them
  redvig sed -n SCRIPT FILE print chosen lines of files
  redvig wc FILE            count lines, words, and bytes
  redvig outline FILE...    list the declarations of source files
  redvig symbols REGEX      find declarations by name
  redvig def NAME...        find declarations; also: def FILE:LINE:COL
  redvig refs NAME...       find uses of one or more names
  redvig package [NAME [DIR]] list packages, or the files and imports of one
  redvig code 'f($X, 1)'    find code by its shape, with placeholders
  redvig index [status]     build, show, or delete the index of a repository

JetBrains IDEs, also as an MCP tool:
  redvig ide                list the running IDEs, their projects, and the plugin
  redvig ide install        put the redvig plugin into the installed IDEs
  redvig ide download       download an IDE from JetBrains (several gigabytes)
  redvig ide start          start an installed IDE, optionally with a project
  redvig ide run -e CODE    compile Kotlin and run it inside the IDE
  redvig ide open DIR       open a project in a running IDE
  redvig ide windows        list the IDE windows; also: ide screenshot, ide input

Privacy: only after a person said yes, redvig sends usage statistics at most once a week: a random ID, and how often each
  command ran. Off: redvig telemetry off, REDVIG_ANALYTICS=0, or DO_NOT_TRACK=1
  https://redvig.dev/privacy/

Exit codes:
  0                         success
  1                         runtime failure
  2                         usage error
";

const TELEMETRY_HELP: &str = "\
Usage: redvig telemetry [on|off]
  Without an argument, says whether redvig sends usage statistics.
  on   send them, at most once a week. Only after the person who uses this computer said yes
  off  send nothing, and delete the random ID and the numbers in ~/.redvig/telemetry
What is sent: https://redvig.dev/privacy/
";

/// Route one invocation to its command. `args` is everything after the binary
/// name. Writes to `stdout`/`stderr`; returns the exit code.
pub fn run(
    args: &[String],
    stdin: &mut dyn std::io::BufRead,
    stdout: &mut (dyn Write + Send),
    stderr: &mut dyn Write,
) -> i32 {
    // The search commands have their own options: `grep -h` is not help.
    if let Some(tool) = args.first().and_then(|a| tools::tool(a)) {
        let code = run_tool(tool, &args[1..], stdin, stdout, stderr);
        match usage() {
            Some(usage) => usage.command(tool.name, tools::failed(tool.name, code)),
            // After the answer, so that it waits for nobody.
            None => ask(false),
        }
        return code;
    }
    // A person who is asked for consent may look here first.
    if let [command, flag] = args
        && command == "telemetry"
        && (flag == "--help" || flag == "-h")
    {
        let _ = write!(stdout, "{TELEMETRY_HELP}");
        return 0;
    }
    // Global and always honored: --version/-V and --help/-h win, but only
    // as the sole argument — an extra argument (a command or a word) is a
    // usage error.
    if let Some(flag) = args.iter().find(|a| a.as_str() == "--version" || a.as_str() == "-V" || a.as_str() == "--help" || a.as_str() == "-h") {
        return global_flag(flag, args, stdout, stderr);
    }

    let Some(command) = args.first() else {
        let _ = write!(stderr, "{USAGE}");
        let _ = stderr.flush();
        return 2;
    };
    let rest = &args[1..];

    match command.as_str() {
        "help" => {
            if !rest.is_empty() {
                let _ = writeln!(stderr, "error: unexpected argument '{}' after help", rest.join(" "));
                let _ = write!(stderr, "{USAGE}");
                let _ = stderr.flush();
                return 2;
            }
            let _ = write!(stdout, "{USAGE}");
            let _ = stdout.flush();
            0
        }
        "mcp" => {
            if let Some(arg) = rest.first() {
                let _ = writeln!(stderr, "error: unknown argument '{arg}' for 'mcp'");
                let _ = write!(stderr, "{USAGE}");
                let _ = stderr.flush();
                return 2;
            }
            let usage = usage().map(Arc::new);
            if let Some(usage) = &usage {
                let _ = writeln!(stderr, "{NOTICE}");
                let _ = stderr.flush();
                usage.clone().start();
            }
            let version = version::version();
            let updates = home::user_home_dir().ok().zip(crate::updater::Config::load());
            let updates = updates.and_then(|(user, config)| {
                crate::updater::Session::start(user.join(home::HOME_DIR), config)
            });
            let code = mcp::run_mcp(stdin, stdout, stderr, &version, index_home(), updates);
            if let Some(usage) = usage {
                usage.finish();
            }
            code
        }
        "install" => {
            let Some(target) = rest.first() else {
                let _ = writeln!(stderr, "error: missing required argument '<target>' for 'install'");
                let _ = write!(stderr, "{USAGE}");
                let _ = stderr.flush();
                return 2;
            };
            if target == "redvig" {
                if let Some(extra) = rest.get(1) {
                    let _ = writeln!(stderr, "error: unknown argument '{extra}' for 'install redvig'");
                    let _ = write!(stderr, "{USAGE}");
                    let _ = stderr.flush();
                    return 2;
                }
                let code = handle_install(stderr);
                // An update runs in the background, after `redvig mcp` said it.
                let updates = std::env::var("REDVIG_UPDATE").is_ok_and(|v| v == "1");
                if code == 0 && !updates {
                    let _ = stderr.flush();
                    ask(true);
                }
                code
            } else if let Some(agent) = plugin::Agent::named(target) {
                if let Some(extra) = rest.get(1) {
                    let _ = writeln!(stderr, "error: unknown argument '{extra}' for 'install {target}'");
                    let _ = write!(stderr, "{USAGE}");
                    return 2;
                }
                handle_plugin(agent, true, stderr)
            } else {
                let _ = writeln!(stderr, "ERROR: unknown install target: {target}");
                let _ = write!(stderr, "{USAGE}");
                let _ = stderr.flush();
                2
            }
        }
        "uninstall" => {
            let (Some(agent), 1) = (rest.first().and_then(|a| plugin::Agent::named(a)), rest.len()) else {
                let _ = writeln!(stderr, "error: 'uninstall' takes claude or codex");
                let _ = write!(stderr, "{USAGE}");
                return 2;
            };
            handle_plugin(agent, false, stderr)
        }
        // Internal: the update supervisor, started by `redvig mcp`.
        "update-run" => {
            let (Some(file), 1) = (rest.first(), rest.len()) else {
                let _ = write!(stderr, "{USAGE}");
                return 2;
            };
            match (home::user_home_dir(), crate::updater::Config::load()) {
                (Ok(user), Some(config)) => {
                    crate::updater::supervise(user.join(home::HOME_DIR), &config, std::path::Path::new(file))
                }
                _ => 1,
            }
        }
        "telemetry" => {
            let home = match home::user_home_dir() {
                Ok(user) => user.join(home::HOME_DIR),
                Err(e) => {
                    let _ = writeln!(stderr, "redvig: telemetry: {e}");
                    return 1;
                }
            };
            let choice = match rest {
                [] => None,
                [one] if one == "on" || one == "off" => Some(one == "on"),
                _ => {
                    let _ = writeln!(stderr, "error: 'telemetry' takes on, off, or nothing");
                    let _ = write!(stderr, "{USAGE}");
                    return 2;
                }
            };
            if let Some(Err(e)) = choice.map(|yes| crate::consent::set(&home, yes)) {
                let _ = writeln!(stderr, "redvig: telemetry: cannot store the answer: {e}");
                return 1;
            }
            let _ = writeln!(stdout, "{}", Usage::status(home));
            0
        }
        "verify-script" => {
            let (Some(file), 1) = (rest.first(), rest.len()) else {
                let _ = writeln!(stderr, "error: 'verify-script' takes one file");
                let _ = write!(stderr, "{USAGE}");
                return 2;
            };
            let checked = crate::script::built_in_keys()
                .and_then(|keys| crate::script::verify_file(std::path::Path::new(file), &keys));
            match checked {
                Ok((id, _)) => {
                    let _ = writeln!(stdout, "{id}");
                    0
                }
                Err(e) => {
                    let _ = writeln!(stderr, "redvig: verify-script: {e}");
                    1
                }
            }
        }
        _ => {
            let _ = writeln!(stderr, "error: unknown command '{command}'");
            let _ = write!(stderr, "{USAGE}");
            let _ = stderr.flush();
            2
        }
    }
}

/// Asks a person whether redvig may send usage statistics, once.
fn ask(installing: bool) {
    if let Ok(user) = home::user_home_dir() {
        Usage::ask(user.join(home::HOME_DIR), installing);
    }
}

/// `None` when the usage statistics are off (specs/cli/telemetry.md).
fn usage() -> Option<Usage> {
    Usage::load(home::user_home_dir().ok()?.join(home::HOME_DIR))
}

fn run_tool(
    tool: &tools::Tool,
    args: &[String],
    mut stdin: &mut dyn std::io::BufRead,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> i32 {
    let cache = tools::Cache::default();
    let cx = std::env::current_dir().and_then(|cwd| tools::Context::new(&cwd, index_home(), &cache));
    let cx = match cx {
        Ok(cx) => cx,
        Err(e) => {
            let _ = writeln!(stderr, "{}: the working directory: {e}", tool.name);
            return 2;
        }
    };
    let mut stdout = std::io::BufWriter::with_capacity(1 << 16, stdout);
    let out = tools::Out::new(&mut stdout, usize::MAX);
    let args = args.iter().map(Into::into).collect();
    let mut io = tools::Io { stdin: Some(&mut stdin), out, err: stderr, images: None };
    let code = tools::run(tool, &cx, args, &mut io);
    io.out.flush();
    if let Some(e) = io.out.failed.take() {
        let _ = writeln!(io.err, "{}: cannot write the output: {e}", tool.name);
        return 2;
    }
    code
}

/// Where the index lives. `REDVIG_NO_INDEX=1` turns it off: every command then
/// reads the disk, with the same results.
fn index_home() -> Option<PathBuf> {
    if std::env::var("REDVIG_NO_INDEX").is_ok_and(|v| v == "1") {
        return None;
    }
    home::user_home_dir().ok().map(|h| h.join(home::HOME_DIR))
}

/// A global flag: it wins wherever it appears. Any other argument — before
/// or after the flag — makes it a usage error.
fn global_flag(flag: &str, args: &[String], stdout: &mut dyn Write, stderr: &mut dyn Write) -> i32 {
    let is_version = flag == "--version" || flag == "-V";
    let extras: Vec<&str> = args.iter().filter(|a| a.as_str() != flag).map(String::as_str).collect();
    if !extras.is_empty() {
        let _ = writeln!(stderr, "error: unexpected argument '{}' after {flag}", extras.join(" "));
        let _ = write!(stderr, "{USAGE}");
        let _ = stderr.flush();
        return 2;
    }
    if is_version {
        let _ = write!(stdout, "{}", version::version());
    } else {
        let _ = write!(stdout, "{USAGE}");
    }
    let _ = stdout.flush();
    0
}

/// Split the PATH environment value into individual entries (POSIX: ':').
fn split_path(raw: &str) -> Vec<String> {
    raw.split(':').map(|s| s.to_string()).collect()
}

fn handle_plugin(agent: plugin::Agent, install: bool, stderr: &mut dyn Write) -> i32 {
    let home = match home::user_home_dir() {
        Ok(user) => user.join(home::HOME_DIR),
        Err(e) => {
            let _ = writeln!(stderr, "redvig: {e}");
            return 1;
        }
    };
    let mut run = plugin::runner(agent);
    if install { plugin::install(agent, &home, &mut run, stderr) } else { plugin::uninstall(agent, &home, &mut run, stderr) }
}

/// Build the production [`install::InstallInput`] from the process environment
/// and run it.
fn handle_install(stderr: &mut dyn Write) -> i32 {
    let platform = if cfg!(unix) { install::Platform::Posix } else { install::Platform::Windows };

    let user_home = match home::user_home_dir() {
        Ok(h) => h,
        Err(e) => {
            let _ = writeln!(stderr, "redvig: install redvig: {e}");
            return 1;
        }
    };
    let home = user_home.join(home::HOME_DIR);

    let getter = |name: &str| std::env::var(name).ok();

    let path_raw = std::env::var("PATH").unwrap_or_default();
    let path_entries: Vec<String> = if platform == install::Platform::Posix {
        split_path(&path_raw)
    } else {
        Vec::new()
    };

    let modules_raw = std::env::var("REDVIG_MODULES").ok();
    let shell = std::env::var("SHELL").ok();
    let zdotdir = std::env::var_os("ZDOTDIR").map(PathBuf::from);
    let is_macos = cfg!(target_os = "macos");
    let (registrar_real, registrar_noop) = (
        crate::path_windows::PowerShellRegistrar,
        crate::path_windows::NoPathRegistration,
    );
    // Test-only seam: integration tests set REDVIG_NO_PATH_REGISTRATION to
    // keep the real user registry out of the way. It is not a supported user
    // flag, and the install script never sets it.
    let registrar: &dyn crate::path_windows::PathRegistrar = if std::env::var("REDVIG_NO_PATH_REGISTRATION").is_ok() {
        let _ = writeln!(stderr, "redvig: PATH registration is off (REDVIG_NO_PATH_REGISTRATION is set; test-only seam)");
        &registrar_noop
    } else {
        &registrar_real
    };
    let current_version = version::version();
    let is_update = std::env::var("REDVIG_UPDATE").is_ok_and(|v| v == "1");
    let input = install::InstallInput {
        platform,
        home: home.clone(),
        user_home,
        modules_raw: modules_raw.as_deref(),
        get_var: &getter,
        current_version: &current_version,
        path_entries,
        shell: shell.as_deref(),
        zdotdir: zdotdir.as_deref(),
        is_macos,
        registrar,
        skip_path: is_update,
        stderr,
    };
    install::install_redvig(input)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_path_splits_on_colon() {
        assert_eq!(
            split_path("/home/me/.redvig/bin:/bin:/usr/bin"),
            vec!["/home/me/.redvig/bin", "/bin", "/usr/bin"]
        );
    }

    #[test]
    fn split_path_keeps_relative_and_unusual_entries() {
        assert_eq!(
            split_path("relative/bin:/bin:"),
            vec!["relative/bin", "/bin", ""]
        );
    }

    #[test]
    fn help_prints_usage_and_exits_0() {
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut stdin = std::io::empty();
        let args: Vec<String> = vec!["--help".to_string()];
        let code = run(&args, &mut stdin, &mut stdout, &mut stderr);
        assert_eq!(code, 0);
        assert!(String::from_utf8_lossy(&stdout).contains("Usage:"));
        assert!(stderr.is_empty());
    }

    #[test]
    fn no_args_prints_usage_on_stderr_and_exits_2() {
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut stdin = std::io::empty();
        let code = run(&[], &mut stdin, &mut stdout, &mut stderr);
        assert_eq!(code, 2);
        assert!(stdout.is_empty());
        assert!(String::from_utf8_lossy(&stderr).contains("Usage:"));
    }

    #[test]
    fn unknown_install_target_exits_2_with_error_and_usage() {
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut stdin = std::io::empty();
        let args = vec!["install".to_string(), "other".to_string()];
        let code = run(&args, &mut stdin, &mut stdout, &mut stderr);
        assert_eq!(code, 2);
        let err = String::from_utf8_lossy(&stderr);
        assert!(err.contains("ERROR: unknown install target: other"), "{err}");
        assert!(err.contains("Usage:"), "{err}");
        assert!(stdout.is_empty());
    }

    #[test]
    fn unknown_command_exits_2() {
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut stdin = std::io::empty();
        let args = vec!["bogus".to_string()];
        let code = run(&args, &mut stdin, &mut stdout, &mut stderr);
        assert_eq!(code, 2);
        assert!(String::from_utf8_lossy(&stderr).contains("unknown command 'bogus'"));
    }

    #[test]
    fn mcp_with_args_is_a_usage_error() {
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut stdin = std::io::empty();
        let args = vec!["mcp".to_string(), "extra".to_string()];
        let code = run(&args, &mut stdin, &mut stdout, &mut stderr);
        assert_eq!(code, 2);
    }

    #[test]
    fn empty_install_is_a_usage_error() {
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut stdin = std::io::empty();
        let args = vec!["install".to_string()];
        let code = run(&args, &mut stdin, &mut stdout, &mut stderr);
        assert_eq!(code, 2);
    }

    #[test]
    fn install_redvig_extra_args_is_a_usage_error() {
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut stdin = std::io::empty();
        let args = vec!["install".to_string(), "redvig".to_string(), "extra".to_string()];
        let code = run(&args, &mut stdin, &mut stdout, &mut stderr);
        assert_eq!(code, 2);
    }

    #[test]
    fn version_flag_with_extra_args_is_a_usage_error() {
        for args in [
            vec!["mcp".to_string(), "--version".to_string()],
            vec!["--version".to_string(), "extra".to_string()],
            vec!["--version".to_string(), "--help".to_string()],
        ] {
            let mut stdout = Vec::new();
            let mut stderr = Vec::new();
            let mut stdin = std::io::empty();
            let code = run(&args, &mut stdin, &mut stdout, &mut stderr);
            assert_eq!(code, 2, "{args:?} should exit 2");
            assert!(stdout.is_empty(), "{args:?} should not print to stdout");
        }
    }

    #[test]
    fn version_prints_the_effective_version() {
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut stdin = std::io::empty();
        let args: Vec<String> = vec!["--version".to_string()];
        let code = run(&args, &mut stdin, &mut stdout, &mut stderr);
        assert_eq!(code, 0);
        assert_eq!(String::from_utf8_lossy(&stdout), version::version());
        assert!(stderr.is_empty());
    }
}
