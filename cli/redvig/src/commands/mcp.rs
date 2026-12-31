//! `redvig mcp` — the stdio MCP server (specs/cli/README.md §redvig mcp). Its
//! tools are the search commands of the CLI (specs/cli/search.md) and `ide`.
//! Newline-delimited JSON-RPC 2.0; stdout carries only frames; diagnostics
//! go to stderr.

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{json, Value};

use crate::cancel::{Calls, Cancel};
use crate::tools::{self, Cache, Context, Io, Out, TOOLS};
use crate::updater::Session;

/// Protocol versions this binary supports. `initialize` echoes the client's
/// requested version when it appears in this list; anything else is answered
/// with the latest supported (the first entry).
const SUPPORTED_PROTOCOL_VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26"];
const LATEST_PROTOCOL_VERSION: &str = "2025-11-25";

/// The MCP logging levels, lowest first, and the client's minimum.
const LEVELS: &[&str] = &["debug", "info", "notice", "warning", "error", "critical", "alert", "emergency"];
const NOTICE: usize = 2;
/// The most text of one tool result: about what clients accept.
/// The search page of the website names it.
const MAX_OUTPUT: usize = 60_000;
static MIN_LEVEL: AtomicUsize = AtomicUsize::new(0);

/// The protocol version to report: the client's, when supported, otherwise
/// the latest this binary speaks.
fn protocol_version(requested: &str) -> &'static str {
    SUPPORTED_PROTOCOL_VERSIONS
        .iter()
        .copied()
        .find(|v| *v == requested)
        .unwrap_or(LATEST_PROTOCOL_VERSION)
}

/// Run the stdio server. `version` is the redvig version stamped into
/// `serverInfo`.
/// With `updates`, a background thread checks for new releases; its restart
/// notice goes to the process's own stdout, one whole frame per write.
pub fn run_mcp(
    stdin: &mut dyn BufRead,
    stdout: &mut (dyn Write + Send),
    stderr: &mut dyn Write,
    version: &str,
    index_home: Option<PathBuf>,
    updates: Option<Session>,
) -> i32 {
    let capabilities = if updates.is_some() { json!({ "tools": {}, "logging": {} }) } else { json!({ "tools": {} }) };
    let logging = updates.is_some();
    if let Some(session) = updates {
        std::thread::spawn(move || session.run(&send_notice, &|line| eprintln!("{line}")));
    }
    let cache = Cache::default();
    let calls = Calls::default();
    let stdout = Mutex::new(stdout);
    // Each call runs in its own thread, so a long search holds up nothing. At
    // the end of the input the scope waits for the calls that still run.
    std::thread::scope(|scope| serve(scope, stdin, &stdout, stderr, version, &capabilities, logging, index_home, &cache, &calls))
}

type Shared<'a, 'b> = &'a Mutex<&'b mut (dyn Write + Send)>;

#[allow(clippy::too_many_arguments)]
fn serve<'scope, 'env: 'scope, 'out>(
    scope: &'scope std::thread::Scope<'scope, 'env>,
    stdin: &mut dyn BufRead,
    stdout: Shared<'env, 'out>,
    stderr: &mut dyn Write,
    version: &str,
    capabilities: &Value,
    logging: bool,
    index_home: Option<PathBuf>,
    cache: &'env Cache,
    calls: &'env Calls,
) -> i32 {
    for line in stdin.lines() {
        let line = match line {
            Ok(l) => l,
            Err(e) => {
                let _ = writeln!(stderr, "redvig: mcp: failed to read a frame: {e}");
                return 1;
            }
        };
        if line.trim().is_empty() {
            continue;
        }
        let frame: Value = match serde_json::from_str(line.trim()) {
            Ok(v) => v,
            Err(_) => {
                write_error(stdout, Value::Null, -32700, "Invalid JSON");
                continue;
            }
        };
        let Some(obj) = frame.as_object() else {
            write_error(stdout, Value::Null, -32600, "Invalid Request");
            continue;
        };
        if !obj.contains_key("id") {
            // A notification — JSON-RPC forbids replying to it.
            if frame["method"] == "notifications/cancelled" {
                calls.cancel(&frame["params"]["requestId"]);
            }
            continue;
        }
        let id = obj.get("id").cloned().unwrap_or(Value::Null);
        let Some(method) = obj.get("method").and_then(|m| m.as_str()) else {
            write_error(stdout, id, -32600, "Invalid Request");
            continue;
        };
        match method {
            "initialize" => {
                let requested = obj
                    .get("params")
                    .and_then(|p| p.get("protocolVersion"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let result = json!({
                    "protocolVersion": protocol_version(requested),
                    "capabilities": capabilities,
                    "serverInfo": { "name": "redvig", "version": version },
                    "instructions": tools::brief::instructions(),
                });
                write_result(stdout, id, result);
            }
            "tools/list" => {
                write_result(stdout, id, json!({ "tools": list_tools() }));
            }
            "tools/call" => {
                let params = obj.get("params").cloned().unwrap_or(Value::Null);
                let home = index_home.clone();
                // Here, not in the thread: the next frame may already cancel the call.
                let cancel = calls.start(&id);
                scope.spawn(move || {
                    // A defect in one call must neither end the session nor
                    // leave the client without an answer.
                    let call = || call_tool(&params, home, cache, &cancel);
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(call));
                    calls.end(&id);
                    match result {
                        // The client no longer waits for an answer.
                        _ if cancel.cancelled() => {}
                        Ok(Ok(result)) => write_result(stdout, id, result),
                        Ok(Err(message)) => write_error(stdout, id, -32602, &message),
                        Err(_) => write_error(stdout, id, -32603, "redvig failed inside this call"),
                    }
                });
            }
            "logging/setLevel" if logging => {
                let level = obj.get("params").and_then(|p| p.get("level")).and_then(|l| l.as_str()).unwrap_or("");
                match LEVELS.iter().position(|l| *l == level) {
                    Some(n) => {
                        MIN_LEVEL.store(n, Ordering::Relaxed);
                        write_result(stdout, id, json!({}));
                    }
                    None => write_error(stdout, id, -32602, "unknown logging level"),
                }
            }
            "ping" => {
                write_result(stdout, id, json!({}));
            }
            _ => {
                write_error(stdout, id, -32601, "method not found");
            }
        }
    }
    0
}

fn list_tools() -> Vec<Value> {
    let describe = |t: &tools::Tool| {
        let brief = t.brief?;
        Some(json!({
            "name": t.name,
            "description": brief,
            "inputSchema": {
                "type": "object",
                "properties": {
                    "args": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "One per item. No shell quoting, pipes, or globs.",
                    },
                    "cwd": {
                        "type": "string",
                        "description": "Absolute directory. Default: where the server started.",
                    },
                },
                "required": ["args"],
            },
            // `ide` runs any code.
            "annotations": { "readOnlyHint": t.name != "ide", "openWorldHint": t.name == "ide" },
        }))
    };
    TOOLS.iter().filter_map(describe).collect()
}

/// Arguments that came as one text: a list written as JSON, or words as in a shell. For a command that takes text or code,
/// a line without an option or a quote is the pattern, with its spaces.
fn one_line(name: &str, line: &str) -> Result<Vec<std::ffi::OsString>, String> {
    if let Ok(list) = serde_json::from_str::<Vec<String>>(line) {
        return Ok(list.into_iter().map(Into::into).collect());
    }
    let whole = matches!(name, "rg" | "code") && !line.starts_with(['-', '"', '\'']);
    if whole {
        return Ok(vec![line.into()]);
    }
    let (mut words, mut word, mut quote) = (vec![], None::<String>, None);
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match quote {
            Some(q) if c == q => quote = None,
            None if c.is_whitespace() => words.extend(word.take().map(Into::into)),
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            _ if c == '\\' && quote != Some('\'') && chars.peek().is_some_and(|n| matches!(n, '"' | '\'' | '\\' | '$' | ' ')) => {
                word.get_or_insert_default().extend(chars.next());
            }
            _ => word.get_or_insert_default().push(c),
        }
    }
    if quote.is_some() {
        return Err("args must be an array of strings: this text has a quote that does not end".into());
    }
    words.extend(word.map(Into::into));
    Ok(words)
}

/// Runs one tool. The error is for a request that names no tool or has wrong
/// parameters; a command that fails is a result.
fn call_tool(params: &Value, index_home: Option<PathBuf>, cache: &Cache, cancel: &Cancel) -> Result<Value, String> {
    let name = params.get("name").and_then(Value::as_str).ok_or("the tool name is missing")?;
    let tool = tools::tool(name).ok_or_else(|| format!("unknown tool: {name}"))?;
    let input = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
    let args = match input.get("args") {
        None => vec![],
        Some(Value::Array(list)) => list
            .iter()
            .map(|a| a.as_str().map(Into::into).ok_or("args must be strings"))
            .collect::<Result<Vec<std::ffi::OsString>, _>>()?,
        Some(Value::String(line)) => one_line(name, line)?,
        Some(_) => return Err("args must be an array of strings".into()),
    };
    let cwd = match input.get("cwd") {
        None | Some(Value::Null) => std::env::current_dir().map_err(|e| e.to_string())?,
        Some(Value::String(s)) if Path::new(s).is_absolute() => PathBuf::from(s),
        Some(_) => return Err("cwd must be an absolute path".into()),
    };
    let (mut out, mut err, mut images) = (Vec::new(), Log::default(), Vec::new());
    let (code, cut) = match Context::new(&cwd, index_home, cache) {
        Ok(cx) => {
            let mut io = Io { stdin: None, out: Out::new(&mut out, MAX_OUTPUT), err: &mut err, images: Some(&mut images) };
            io.out.cancel = cancel.clone();
            let code = tools::run(tool, &cx, args, &mut io);
            (code, io.out.cut)
        }
        Err(e) => {
            let _ = writeln!(err, "{}: {e}", cwd.display());
            (2, false)
        }
    };
    let mut text = answer(&out, cut, &err, tool.name == "ide");
    if text.is_empty() {
        text = if code == 1 { "(no matches)".into() } else { "(no output)".into() };
    }
    let failed = tools::failed(tool.name, code);
    crate::telemetry::count(tool.name, failed);
    let mut content = vec![json!({ "type": "text", "text": text })];
    content.extend(images.iter().map(|data| json!({ "type": "image", "data": data, "mimeType": "image/png" })));
    Ok(json!({ "content": content, "isError": failed }))
}

/// The errors of a call: all of them, or the first and the last ones.
#[derive(Default)]
struct Log {
    bytes: Vec<u8>,
    dropped: bool,
}

impl Write for Log {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.bytes.extend(bytes);
        if self.bytes.len() > 4 * MAX_OUTPUT {
            self.bytes.drain(MAX_OUTPUT..self.bytes.len() - MAX_OUTPUT);
            self.dropped = true;
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Log {
    /// At most `max` bytes. The last lines say why the command failed, so the middle goes.
    fn text(&self, max: usize) -> String {
        let all = String::from_utf8_lossy(&self.bytes);
        if !self.dropped && all.len() <= max {
            return all.into_owned();
        }
        let marker = "[some errors left out]\n";
        let half = (max - marker.len() - 1) / 2;
        let mut head = clip(&all, half).to_string();
        if !head.ends_with('\n') {
            head.push('\n');
        }
        let tail = &all[all.ceil_char_boundary(all.len() - half)..];
        // From the start of a line, unless there is just one.
        let line = tail.find('\n').map_or(0, |i| i + 1);
        head + marker + if line < tail.len() { &tail[line..] } else { tail }
    }
}

/// At most the first `max` bytes: whole lines only, unless there is just one.
fn clip(text: &str, max: usize) -> &str {
    let part = &text[..text.floor_char_boundary(max)];
    part.rfind('\n').map_or(part, |i| &part[..=i])
}

/// The output and then the errors, in at most `MAX_OUTPUT` bytes; says what was cut.
fn answer(out: &[u8], cut: bool, err: &Log, ide: bool) -> String {
    // `ide` reports dialogs and logged exceptions before the error that ended the code.
    let err = err.text(if ide { MAX_OUTPUT / 3 } else { MAX_OUTPUT / 10 });
    let out = String::from_utf8_lossy(out);
    if !cut && out.len() + err.len() <= MAX_OUTPUT {
        return out.into_owned() + &err;
    }
    let hint = if ide { "the code was not stopped by this; print less" } else { "narrow the search, or use -l, -c, or -m" };
    let marker = format!("[output cut at {MAX_OUTPUT} bytes: {hint}]\n");
    // The cut may be inside a character.
    let out = if cut { out.trim_end_matches('\u{FFFD}') } else { &out };
    let mut text = clip(out, MAX_OUTPUT - err.len() - marker.len() - 1).to_string();
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text + &marker + &err
}

/// Sends the restart notice: always on stderr, and as an MCP log message
/// unless the client asked for higher levels only.
fn send_notice(text: &str) {
    eprintln!("{text}");
    if MIN_LEVEL.load(Ordering::Relaxed) <= NOTICE {
        let frame = json!({
            "jsonrpc": "2.0",
            "method": "notifications/message",
            "params": { "level": LEVELS[NOTICE], "logger": "redvig", "data": text },
        });
        write_frame(&Mutex::new(&mut std::io::stdout()), &frame);
    }
}

fn write_result(stdout: Shared, id: Value, result: Value) {
    let frame = json!({ "jsonrpc": "2.0", "id": id, "result": result });
    write_frame(stdout, &frame);
}

fn write_error(stdout: Shared, id: Value, code: i64, message: &str) {
    let frame = json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": message },
    });
    write_frame(stdout, &frame);
}

fn write_frame(stdout: Shared, frame: &Value) {
    // One write per frame: stdout locks per write, so frames of the update
    // thread and of the request loop never mix.
    let mut line = serde_json::to_string(frame).unwrap_or_else(|_| "{\"jsonrpc\":\"2.0\",\"id\":null,\"error\":{\"code\":-32600,\"message\":\"Invalid Request\"}}".to_string());
    line.push('\n');
    let mut stdout = stdout.lock().unwrap_or_else(|e| e.into_inner());
    let _ = stdout.write_all(line.as_bytes());
    let _ = stdout.flush();
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn log(text: &str) -> Log {
        let mut log = Log::default();
        text.as_bytes().chunks(1000).for_each(|c| log.write_all(c).unwrap());
        log
    }

    #[test]
    fn an_answer_is_bounded_and_says_what_is_missing() {
        let cut = "[output cut at 60000 bytes";
        assert_eq!(answer(b"a\n", false, &log("e\n"), false), "a\ne\n");
        let full = "x".repeat(MAX_OUTPUT);
        assert_eq!(answer(full.as_bytes(), false, &log(""), false), full);

        // Output that fits alone, but not together with the errors.
        let errors: String = (0..3000).map(|i| format!("cat: missing-{i}\n")).collect();
        let text = answer("1234567\n".repeat(7000).as_bytes(), false, &log(&errors), false);
        assert!(text.len() <= MAX_OUTPUT && text.contains(cut));
        assert!(text.contains("cat: missing-0\n") && text.contains("\n[some errors left out]\ncat: "));
        assert!(text.ends_with("\ncat: missing-2999\n"));
        assert!(text.lines().all(|l| l == "1234567" || l.starts_with("cat: missing-") || l.starts_with('[')), "whole lines");

        // Far more errors than are kept, in one line and in characters of several bytes.
        let text = answer(b"", false, &log(&("é".repeat(500_000) + "\nthe reason\n")), true);
        assert!(text.len() <= MAX_OUTPUT && text.ends_with("the reason\n") && !text.contains('\u{FFFD}'));

        // One long line, cut inside a character.
        let line = "é".repeat(MAX_OUTPUT);
        let text = answer(&line.as_bytes()[..MAX_OUTPUT - 1], true, &log("why\n"), false);
        assert!(text.len() <= MAX_OUTPUT && text.len() > MAX_OUTPUT - 200 && !text.contains('\u{FFFD}'));
        assert!(text.contains(cut) && text.ends_with("why\n"));
    }

    #[test]
    fn only_tools_that_change_nothing_are_marked_read_only() {
        for tool in list_tools() {
            let name = tool["name"].as_str().unwrap();
            assert_eq!(tool["annotations"]["readOnlyHint"], !matches!(name, "index" | "ide"), "{name}");
        }
    }

    fn mcp(input: &str) -> String {
        let mut stdin = input.as_bytes();
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let code = run_mcp(&mut stdin, &mut stdout, &mut stderr, "0.1.0", None, None);
        assert_eq!(code, 0, "mcp must exit 0 on clean EOF");
        String::from_utf8_lossy(&stdout).to_string()
    }

    #[test]
    fn initialize_round_trip() {
        let out = mcp("{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2025-11-25\",\"capabilities\":{},\"clientInfo\":{\"name\":\"test\",\"version\":\"1.0\"}}}\n");
        let frame: Value = serde_json::from_str(out.trim()).unwrap();
        assert_eq!(frame["jsonrpc"], "2.0");
        assert_eq!(frame["id"], 1);
        assert_eq!(frame["result"]["protocolVersion"], "2025-11-25");
        assert_eq!(frame["result"]["serverInfo"]["name"], "redvig");
        assert_eq!(frame["result"]["serverInfo"]["version"], "0.1.0");
        assert_eq!(frame["result"]["capabilities"]["tools"], serde_json::json!({}));
    }

    #[test]
    fn initialize_echoes_a_supported_protocol_version() {
        for v in ["2025-11-25", "2025-06-18", "2025-03-26"] {
            let out = mcp(&format!(
                "{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{{\"protocolVersion\":\"{v}\"}}}}\n"
            ));
            let frame: Value = serde_json::from_str(out.trim()).unwrap();
            assert_eq!(frame["result"]["protocolVersion"], v, "requested {v} must echo back");
        }
    }

    #[test]
    fn initialize_falls_back_to_the_latest_supported_version() {
        for v in ["1999-01-01", "2025-07-01", "not-a-version"] {
            let out = mcp(&format!(
                "{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{{\"protocolVersion\":\"{v}\"}}}}\n"
            ));
            let frame: Value = serde_json::from_str(out.trim()).unwrap();
            assert_eq!(frame["result"]["protocolVersion"], "2025-11-25", "unsupported {v} must fall back");
        }
        // No protocolVersion in params: the latest is answered.
        let out = mcp("{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{}}\n");
        let frame: Value = serde_json::from_str(out.trim()).unwrap();
        assert_eq!(frame["result"]["protocolVersion"], "2025-11-25");
    }

    #[test]
    fn notifications_get_no_response() {
        let out = mcp("{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\",\"params\":{}}\n");
        assert_eq!(out.trim(), "", "notifications must not produce a frame: {out}");
    }

    #[test]
    fn tools_list_and_ping() {
        let out = mcp(
            "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/list\"}\n{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"ping\"}\n",
        );
        let frames: Vec<Value> = out.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!(frames.len(), 2);
        let tools = frames[0]["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 8);
        assert!(tools.iter().any(|t| t["name"] == "rg"));
        assert_eq!(frames[1]["result"], serde_json::json!({}));
    }

    #[test]
    fn unknown_method_errors_with_32601() {
        let out = mcp("{\"jsonrpc\":\"2.0\",\"id\":4,\"method\":\"resources/list\"}\n");
        let frame: Value = serde_json::from_str(out.trim()).unwrap();
        assert_eq!(frame["error"]["code"], -32601);
    }

    #[test]
    fn garbage_frame_errors_with_32700_and_session_continues() {
        let out = mcp("not json\n{\"jsonrpc\":\"2.0\",\"id\":5,\"method\":\"ping\"}\n");
        let frames: Vec<Value> = out.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!(frames.len(), 2);
        assert_eq!(frames[0]["error"]["code"], -32700);
        assert_eq!(frames[1]["result"], serde_json::json!({}));
    }

    #[test]
    fn non_object_frame_errors_with_32600() {
        let out = mcp("[\"not\",\"an\",\"object\"]\n");
        let frame: Value = serde_json::from_str(out.trim()).unwrap();
        assert_eq!(frame["error"]["code"], -32600);
    }

    #[test]
    fn request_without_method_errors_with_32600() {
        let out = mcp("{\"jsonrpc\":\"2.0\",\"id\":6}\n");
        let frame: Value = serde_json::from_str(out.trim()).unwrap();
        assert_eq!(frame["error"]["code"], -32600);
    }

    #[test]
    fn id_is_echoed_back() {
        let out = mcp("{\"jsonrpc\":\"2.0\",\"id\":\"abc-123\",\"method\":\"ping\"}\n");
        let frame: Value = serde_json::from_str(out.trim()).unwrap();
        assert_eq!(frame["id"], "abc-123");
    }
}
