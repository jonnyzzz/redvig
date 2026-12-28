//! The calls that coding agents really make, without a model: a small repository
//! (`agent_calls/repo.txt`) and a table of calls with their complete answers (`agent_calls/calls.txt`),
//! both written by hand from saved runs of agents.
//!
//! Each call must give the same answer without the index, with a new index, with a warm one, and over MCP.
//! `REDVIG_PROFILE=N` repeats each call N times on the warm index and prints the times.

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Instant;

use serde_json::{Value, json};

const REPO: &str = include_str!("agent_calls/repo.txt");
const CALLS: &str = include_str!("agent_calls/calls.txt");

fn redvig() -> PathBuf {
    let Ok(p) = std::env::var("REDVIG_BIN") else {
        return option_env!("CARGO_BIN_EXE_redvig").expect("the redvig binary").into();
    };
    let r = runfiles::Runfiles::create().expect("runfiles");
    r.rlocation_from(&p, option_env!("REPOSITORY_NAME").expect("REPOSITORY_NAME")).expect("a runfile")
}

/// The repository and a home directory, deleted at the end.
struct Repo {
    base: PathBuf,
}

impl Drop for Repo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}

impl Repo {
    fn new(name: &str) -> Repo {
        let base = std::env::temp_dir().join(format!("redvig-agent-calls-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("home")).unwrap();
        fs::create_dir_all(base.join("repo/.git")).unwrap();
        let repo = Repo { base: if cfg!(windows) { base } else { fs::canonicalize(base).unwrap() } };
        for file in REPO.replace("\r\n", "\n").strip_prefix("== ").unwrap().split("\n== ") {
            let (path, text) = file.split_once('\n').unwrap();
            repo.write(path, &format!("{}\n", text.trim_end_matches('\n')));
        }
        repo
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.base.join("repo").join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn command(&self) -> Command {
        let home = self.base.join("home");
        let mut c = Command::new(redvig());
        c.current_dir(self.base.join("repo")).env("HOME", &home).env("USERPROFILE", &home).env("REDVIG_ANALYTICS", "0");
        c.env_remove("XDG_CONFIG_HOME").env_remove("REDVIG_NO_INDEX").stdin(Stdio::null());
        c
    }

    /// The answer as `calls.txt` has it: the output, then the messages, then the code when it is not 0.
    fn run(&self, call: &Call, index: bool) -> String {
        let mut c = self.command();
        if !index {
            c.env("REDVIG_NO_INDEX", "1");
        }
        let o = c.args(&call.args).output().unwrap();
        let mut text = String::from_utf8(o.stdout).unwrap() + &String::from_utf8(o.stderr).unwrap();
        if o.status.code() != Some(0) {
            text += &format!("exit {}\n", o.status.code().unwrap());
        }
        text.replace(&self.base.join("repo").display().to_string(), "REPO")
    }
}

struct Call {
    line: String,
    args: Vec<String>,
    answer: String,
}

/// `$ COMMAND` and the answer under it, up to the next `$ ` or `# ` line. Words stand between spaces;
/// one with spaces stands in single quotes.
fn calls() -> Vec<Call> {
    let mut all: Vec<Call> = Vec::new();
    let mut inside = false;
    for line in CALLS.replace("\r\n", "\n").lines() {
        if let Some(command) = line.strip_prefix("$ ") {
            let parts = command.split('\'').enumerate();
            let args = parts.flat_map(|(i, p)| if i % 2 == 1 { vec![p.to_string()] } else { p.split_whitespace().map(String::from).collect() });
            all.push(Call { line: command.to_string(), args: args.collect(), answer: String::new() });
            inside = true;
        } else if line.starts_with("# ") {
            inside = false;
        } else if inside {
            all.last_mut().unwrap().answer += &format!("{line}\n");
        }
    }
    for call in &mut all {
        // An empty line stands between two calls.
        call.answer = call.answer.trim_end_matches('\n').to_string();
    }
    all
}

/// All differences at once, in the form of `calls.txt`.
fn check(what: &str, answers: Vec<(&Call, String)>) {
    let wrong: Vec<String> = answers.iter().filter(|(c, a)| a.trim_end_matches('\n') != c.answer).map(|(c, a)| format!("$ {}\n{a}", c.line)).collect();
    assert!(wrong.is_empty(), "{what}: {} of {} answers differ; they are now:\n\n{}", wrong.len(), answers.len(), wrong.join("\n"));
}

#[test]
fn without_the_index() {
    let (repo, calls) = (Repo::new("disk"), calls());
    assert!(calls.len() > 30, "{}", calls.len());
    check("without the index", calls.iter().map(|c| (c, repo.run(c, false))).collect());
}

#[test]
fn with_a_new_index_and_a_warm_one() {
    let (repo, calls) = (Repo::new("index"), calls());
    let ask = || calls.iter().map(|c| (c, repo.run(c, true))).collect::<Vec<_>>();
    check("with a new index", ask());
    check("with a warm index", ask());
    let times: usize = std::env::var("REDVIG_PROFILE").ok().and_then(|n| n.parse().ok()).unwrap_or(0);
    for call in calls.iter().filter(|_| times > 0) {
        let mut ms: Vec<f64> = (0..times).map(|_| { let t = Instant::now(); repo.run(call, true); t.elapsed().as_secs_f64() * 1e3 }).collect();
        ms.sort_by(f64::total_cmp);
        println!("{:8.1} ms  {}", ms[times / 2], call.line);
    }
}

/// An agent edits between its calls: the answers follow each change, and come back with it.
#[test]
fn while_files_change() {
    let (repo, calls) = (Repo::new("change"), calls());
    let find = |line: &str| calls.iter().find(|c| c.line == line).unwrap_or_else(|| panic!("no call {line}"));
    let refs = find("refs EventListener -k inherit");
    check("before the change", vec![(refs, repo.run(refs, true))]);
    repo.write("events/src/main/java/org/acme/events/New.java", "package org.acme.events;\nclass New implements EventListener { public void onEvent(Event e) {} }\n");
    let changed = repo.run(refs, true);
    assert!(changed.contains("New.java") && changed.contains("MailListener.java"), "{changed}");
    assert_eq!(changed, repo.run(refs, false));
    fs::remove_file(repo.base.join("repo/events/src/main/java/org/acme/events/New.java")).unwrap();
    check("after the change", calls.iter().map(|c| (c, repo.run(c, true))).collect());
}

/// The agents ask one server that lives through the whole task.
#[test]
fn over_mcp() {
    let (repo, calls) = (Repo::new("mcp"), calls());
    let mut child = repo.command().arg("mcp").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    for call in &calls {
        let params = json!({ "name": call.args[0], "arguments": { "args": &call.args[1..], "cwd": repo.base.join("repo") } });
        writeln!(child.stdin.as_mut().unwrap(), "{}", json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": params })).unwrap();
        let answer: Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
        let text = answer["result"]["content"][0]["text"].as_str().unwrap_or_else(|| panic!("{}: {answer}", call.line));
        // Over MCP the answer can have a hint more; the output of the command must be there as it is.
        let output = repo.command().args(&call.args).output().unwrap();
        let output = String::from_utf8(output.stdout).unwrap();
        assert!(text.contains(output.trim_end()), "{}:\n{text}\nand the command gives\n{output}", call.line);
        assert_eq!(answer["result"]["isError"].as_bool().unwrap_or(false), call.answer.ends_with("exit 2"), "{}: {text}", call.line);
    }
    drop(child.stdin.take());
    assert!(child.wait().unwrap().success());
}
