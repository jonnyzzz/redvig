//! `redvig mcp` — the stdio MCP server stub (specs/cli + README.md §redvig mcp).
//! Newline-delimited JSON-RPC 2.0; stdout carries only frames; diagnostics
//! go to stderr.

use std::io::{BufRead, Write};
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{json, Value};

use crate::updater::Session;

/// Protocol versions this binary supports. `initialize` echoes the client's
/// requested version when it appears in this list; anything else is answered
/// with the latest supported (the first entry).
const SUPPORTED_PROTOCOL_VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26"];
const LATEST_PROTOCOL_VERSION: &str = "2025-11-25";

/// The MCP logging levels, lowest first, and the client's minimum.
const LEVELS: &[&str] = &["debug", "info", "notice", "warning", "error", "critical", "alert", "emergency"];
const NOTICE: usize = 2;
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
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    version: &str,
    updates: Option<Session>,
) -> i32 {
    let capabilities = if updates.is_some() { json!({ "tools": {}, "logging": {} }) } else { json!({ "tools": {} }) };
    let logging = updates.is_some();
    if let Some(session) = updates {
        std::thread::spawn(move || session.run(&send_notice, &|line| eprintln!("{line}")));
    }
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
                });
                write_result(stdout, id, result);
            }
            "tools/list" => {
                write_result(stdout, id, json!({ "tools": [] }));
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
    let _ = stdout.flush();
    0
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
        write_frame(&mut std::io::stdout(), &frame);
    }
}

fn write_result(stdout: &mut dyn Write, id: Value, result: Value) {
    let frame = json!({ "jsonrpc": "2.0", "id": id, "result": result });
    write_frame(stdout, &frame);
}

fn write_error(stdout: &mut dyn Write, id: Value, code: i64, message: &str) {
    let frame = json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": message },
    });
    write_frame(stdout, &frame);
}

fn write_frame(stdout: &mut dyn Write, frame: &Value) {
    // One write per frame: stdout locks per write, so frames of the update
    // thread and of the request loop never mix.
    let mut line = serde_json::to_string(frame).unwrap_or_else(|_| "{\"jsonrpc\":\"2.0\",\"id\":null,\"error\":{\"code\":-32600,\"message\":\"Invalid Request\"}}".to_string());
    line.push('\n');
    let _ = stdout.write_all(line.as_bytes());
    let _ = stdout.flush();
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn mcp(input: &str) -> String {
        let mut stdin = input.as_bytes();
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let code = run_mcp(&mut stdin, &mut stdout, &mut stderr, "0.1.0", None);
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
        assert_eq!(frames[0]["result"]["tools"], serde_json::json!([]));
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
