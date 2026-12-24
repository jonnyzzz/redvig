//! `redvig ide windows`, `screenshot`, `input`, and `open` against a socket that
//! answers like the plugin (specs/intellij/plugin.md). A real IDE runs in
//! intellij/smoke/smoke.sh.
#![cfg(unix)]

use std::fs;
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use serde_json::{Value, json};

fn redvig() -> PathBuf {
    match std::env::var("REDVIG_BIN") {
        Ok(p) => {
            let r = runfiles::Runfiles::create().expect("runfiles");
            r.rlocation_from(&p, option_env!("REPOSITORY_NAME").expect("REPOSITORY_NAME")).expect("the redvig binary")
        }
        Err(_) => option_env!("CARGO_BIN_EXE_redvig").expect("the redvig binary").into(),
    }
}

struct Ide {
    base: PathBuf,
}

impl Drop for Ide {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}

/// Reads one request, and answers with the events for its class.
fn answer(mut stream: UnixStream) {
    let mut head = [0; 13 + 64 + 4];
    stream.read_exact(&mut head).unwrap();
    let mut header = vec![0; u32::from_be_bytes(head[77..].try_into().unwrap()) as usize];
    stream.read_exact(&mut header).unwrap();
    let header = String::from_utf8(header).unwrap();
    let class = header.lines().find_map(|l| l.strip_prefix("class=dev.redvig.runtime.")).unwrap();
    let arguments: Vec<&str> = header.lines().filter(|l| l.starts_with("arg.")).collect();
    let arguments = arguments.join(" ");
    // The JAR.
    stream.read_exact(&mut [0; 3]).unwrap();
    let png = if arguments.contains("arg.window=big") { "iVBO".repeat(50_000) } else { "iVBORw==".into() };
    if arguments.contains("arg.window=quiet") {
        // Until the client leaves.
        let _ = stream.read(&mut [0]);
        return;
    }
    let events: Vec<(&str, &str)> = match class {
        "Describe" => vec![("project", "id-1\ndemo\n/demo")],
        "TakeScreenshot" => vec![("image", &png), ("output", &arguments)],
        "SendInput" if arguments.contains("arg.window=gone") => vec![("failed", "no window gone is open")],
        _ => vec![("output", &arguments)],
    };
    for (kind, text) in events.into_iter().chain([("done", "")]) {
        // The reader may leave after `failed`.
        let _ = writeln!(stream, "{}", json!({ "type": kind, "text": text }));
    }
}

impl Ide {
    fn start(name: &str) -> Ide {
        // Not the long temporary directory of Bazel: a socket path has about 100 bytes.
        let base = PathBuf::from(format!("/tmp/redvig-ide-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join(".redvig/ide")).unwrap();
        fs::create_dir_all(base.join("module/redvig/lib")).unwrap();
        fs::write(base.join("module/redvig/lib/redvig.jar"), "x").unwrap();
        fs::write(base.join("module/redvig-runtime.jar"), "jar").unwrap();
        let socket = base.join("s");
        let listener = UnixListener::bind(&socket).unwrap();
        let port = json!({ "schema": 1, "pid": 7, "socket": socket, "ide": { "name": "Test", "version": "1", "build": "T-1" } });
        fs::write(base.join(".redvig/ide/7.json"), port.to_string()).unwrap();
        std::thread::spawn(move || listener.incoming().for_each(|s| answer(s.unwrap())));
        Ide { base }
    }

    fn command(&self) -> Command {
        let mut c = Command::new(redvig());
        c.current_dir(&self.base).env("HOME", &self.base).env("TMPDIR", &self.base).env("REDVIG_NO_UPDATE", "1");
        c.env("REDVIG_MODULE_INTELLIJ", self.base.join("module/redvig/lib/redvig.jar"));
        c
    }

    fn run(&self, args: &[&str]) -> (i32, String) {
        let Output { status, stdout, stderr } = self.command().arg("ide").args(args).output().unwrap();
        (status.code().unwrap(), String::from_utf8(stdout).unwrap() + &String::from_utf8(stderr).unwrap())
    }
}

#[test]
fn actions_send_their_arguments() {
    let ide = Ide::start("args");
    assert_eq!(ide.run(&["windows"]), (0, "pid 7  Test 1 (T-1)\n\n".into()));
    assert_eq!(ide.run(&["input", "--window", "w-1", "press:A"]), (0, "arg.window=w%2D1 arg.sequence=press%3AA\n".into()));
    assert_eq!(ide.run(&["input", "--window", "gone", "press:A"]), (1, "ide: no window gone is open\n".into()));

    let (code, out) = ide.run(&["open", "module"]);
    assert!(code == 0 && out.starts_with("arg.path=") && out.ends_with("%2Fmodule\n"), "{out}");
}

#[test]
fn wrong_arguments_run_nothing() {
    let ide = Ide::start("usage");
    for args in [
        &["input", "press:A"][..],
        &["input", "--window", "w-1"],
        &["input", "--project", "demo", "--window", "w-1", "press:A"],
        &["open"],
        &["open", "missing"],
        &["open", "--trust", "module"],
        &["windows", "extra"],
        &["windows", "--pid", "8"],
        &["screenshot", "a.png", "b.png"],
    ] {
        let (code, out) = ide.run(args);
        assert_eq!(code, 2, "{args:?}: {out}");
    }
}

#[test]
fn the_cli_saves_a_screenshot() {
    let ide = Ide::start("file");
    let (code, out) = ide.run(&["screenshot", "a.png"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.starts_with("arg.project=id%2D1\nimage "), "{out}");
    assert_eq!(fs::read(ide.base.join("a.png")).unwrap(), b"\x89PNG");

    let (_, out) = ide.run(&["screenshot", "--window", "w-1"]);
    let path = Path::new(out.trim_end().rsplit_once("\nimage ").unwrap().1);
    assert!(out.starts_with("arg.window=w%2D1\n"), "{out}");
    assert_eq!(fs::read(path).unwrap(), b"\x89PNG");
    assert_eq!(fs::metadata(path).unwrap().permissions().mode() & 0o777, 0o600);
}

#[test]
fn the_deadline_is_for_the_whole_command() {
    let ide = Ide::start("late");
    let start = std::time::Instant::now();
    let (code, out) = ide.run(&["input", "--window", "quiet", "--timeout", "1", "press:A"]);
    assert_eq!((code, out.as_str()), (1, "ide: cancelled after 1 s; see --timeout\n"));
    assert!(start.elapsed().as_secs() < 20);
    for args in [&["input", "--window", "w-1", "press:A"][..], &["open", "module"], &["windows"], &["screenshot", "a.png"]] {
        let (code, out) = ide.run(&[args, &["--timeout", "0"]].concat());
        assert!(code == 2 && out.contains("nothing was run"), "{args:?}: {out}");
    }
    assert!(!ide.base.join("a.png").exists());
}

/// The result of `ide` over MCP.
fn mcp(ide: &Ide, args: &[&str]) -> Value {
    let mut child = ide.command().arg("mcp").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let params = json!({ "name": "ide", "arguments": { "args": args, "cwd": ide.base } });
    let request = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": params });
    writeln!(child.stdin.take().unwrap(), "{request}").unwrap();
    let answer: Value = serde_json::from_slice(&child.wait_with_output().unwrap().stdout).unwrap();
    answer["result"].clone()
}

#[test]
fn mcp_answers_with_the_image() {
    let ide = Ide::start("mcp");
    let content = json!([
        { "type": "text", "text": "arg.project=id%2D1\n" },
        { "type": "image", "data": "iVBORw==", "mimeType": "image/png" },
    ]);
    assert_eq!(mcp(&ide, &["screenshot"]), json!({ "content": content, "isError": false }));

    // Larger than the limit of the text, which is not for images.
    let big = mcp(&ide, &["screenshot", "--window", "big"]);
    assert_eq!(big["content"][0]["text"], "arg.window=big\n");
    assert_eq!(big["content"][1]["data"].as_str().unwrap().len(), 200_000);
}
