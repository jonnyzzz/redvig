//! `redvig install codex` as a user runs it, without a model: an agent that only writes down how it was called
//! stands on PATH. Then the plugin is used as the agent would use it: its MCP server is started and asked, and
//! every tool that its instructions name must exist. The home has a space in its name.

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use serde_json::{Value, json};

fn redvig() -> PathBuf {
    let Ok(p) = std::env::var("REDVIG_BIN") else {
        return option_env!("CARGO_BIN_EXE_redvig").expect("the redvig binary").into();
    };
    let r = runfiles::Runfiles::create().expect("runfiles");
    r.rlocation_from(&p, option_env!("REPOSITORY_NAME").expect("REPOSITORY_NAME")).expect("a runfile")
}

struct User {
    home: PathBuf,
}

impl Drop for User {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.home);
    }
}

fn script(path: &Path, unix: &str, windows: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    if cfg!(windows) {
        fs::write(path.with_extension("cmd"), windows.replace('\n', "\r\n")).unwrap();
    } else {
        fs::write(path, unix).unwrap();
        #[cfg(unix)]
        fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    }
}

impl User {
    /// A user with this agent on PATH. As Codex does, it names the server of a plugin once one is added.
    fn with(agent: &str, test: &str) -> User {
        let home = std::env::temp_dir().join(format!("redvig plugin {test} {}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        script(
            &home.join("tools").join(agent),
            "#!/bin/sh\necho \"$*\" >> \"$HOME/calls.txt\"\n[ \"$1\" != mcp ] || grep -q \"plugin add\" \"$HOME/added.txt\" 2>/dev/null || exit 1\n[ \"$2\" != add ] || echo \"$*\" >> \"$HOME/added.txt\"\n",
            "@echo off\necho %*>>\"%USERPROFILE%\\calls.txt\"\nif \"%1\"==\"mcp\" if not exist \"%USERPROFILE%\\added.txt\" exit /b 1\nif \"%2\"==\"add\" echo added>\"%USERPROFILE%\\added.txt\"\nexit /b 0\n",
        );
        User { home }
    }

    fn command(&self, program: &Path) -> Command {
        let mut c = Command::new(program);
        let path = std::env::join_paths([self.home.join("tools"), "/usr/bin".into(), "/bin".into()]).unwrap();
        c.env("HOME", &self.home).env("USERPROFILE", &self.home).env("PATH", path);
        c.env("REDVIG_ANALYTICS", "0").env("REDVIG_NO_UPDATE", "1").current_dir(&self.home).stdin(Stdio::null());
        c
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command(&redvig()).args(args).output().unwrap()
    }

    /// What the agent was asked since the last look.
    fn calls(&self) -> Vec<String> {
        let file = self.home.join("calls.txt");
        let text = fs::read_to_string(&file).unwrap_or_default();
        let _ = fs::remove_file(file);
        text.lines().map(|l| l.trim().replace('"', "")).collect()
    }
}

fn ok(out: &Output) {
    assert!(out.status.success() && out.stdout.is_empty(), "{out:?}");
}

#[test]
fn installs_and_starts() {
    let user = User::with("codex", "codex");
    let folder = user.home.join(".redvig").join("plugins").join("codex");
    for again in [false, true] {
        ok(&user.run(&["install", "codex"]));
        let asked = if again { vec![] } else { vec!["mcp get redvig".to_string()] };
        assert_eq!(user.calls(), [asked, vec![format!("plugin marketplace add {}", folder.display()), "plugin add redvig@redvig".into()]].concat());
    }

    // The launcher that `redvig install redvig` puts there.
    script(
        &user.home.join(".redvig").join("bin").join("redvig"),
        &format!("#!/bin/sh\nexec '{}' \"$@\"\n", redvig().display()),
        &format!("@echo off\n\"{}\" %*\n", redvig().display()),
    );
    let config: Value = serde_json::from_slice(&fs::read(folder.join("redvig/.mcp.json")).unwrap()).unwrap();
    let server = &config["mcpServers"]["redvig"];
    let args = server["args"].as_array().unwrap().iter().map(|a| a.as_str().unwrap());
    let mut child = user.command(Path::new(server["command"].as_str().unwrap())).args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut ask = |method: &str, params: Value| -> Value {
        writeln!(child.stdin.as_mut().unwrap(), "{}", json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params })).unwrap();
        serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap()
    };
    let hello = ask("initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "test", "version": "1" } }));
    assert_eq!(hello["result"]["serverInfo"]["name"], "redvig");
    let list = ask("tools/list", json!({}));
    let tools: Vec<&str> = list["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    // The model learns only here when to use which tool: "- refs: the uses of a name".
    let text = hello["result"]["instructions"].as_str().unwrap();
    let named: Vec<&str> = text.lines().filter_map(|l| l.strip_prefix("- ")?.split(':').next()).collect();
    assert!(named.contains(&"refs") && named.contains(&"def") && named.iter().all(|n| tools.contains(n)), "{named:?} {tools:?}");
    drop(child.stdin.take());
    assert!(child.wait().unwrap().success());

    ok(&user.run(&["uninstall", "codex"]));
    assert_eq!(user.calls(), ["plugin remove redvig@redvig".to_string(), "plugin marketplace remove redvig".into()]);
    assert!(!folder.exists());
}

#[test]
fn without_codex() {
    let user = User::with("other", "other");
    let out = user.run(&["install", "codex"]);
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1));
    assert!(err.contains("codex plugin marketplace add") && err.contains("codex is not on PATH"), "{err}");
    assert_eq!(user.run(&["uninstall", "codex"]).status.code(), Some(1));
    for other in [&["uninstall", "claude"][..], &["uninstall"], &["install", "codex", "more"]] {
        assert_eq!(user.run(other).status.code(), Some(2), "{other:?}");
    }
}
