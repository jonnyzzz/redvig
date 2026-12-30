#!/usr/bin/env python3
"""Runs Codex with the redvig plugin, or Claude Code with the redvig MCP server, in a container, with a home of its own and with debug logs.

  run.py build REDVIG                      makes the image with this Linux binary of redvig
  run.py replay AGENT RECORD.json OUT      no network and no model: the answers come from the record
  run.py record AGENT "QUESTION" OUT       asks the model of MODEL_URL and MODEL_ID, and keeps its answers

OUT gets: events.jsonl (what the agent did), debug.log, requests.jsonl (all that the agent sent to the model),
record.json (for replay), calls.txt (the calls of redvig, with what each printed).
"""
import json
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile

HERE = pathlib.Path(__file__).parent
IMAGE, NETWORK = "redvig-plugins", "redvig-plugins"
VERSIONS = {"CLAUDE": "2.1.358", "CODEX": "0.180.0"}
AGENTS = {
    "claude": """claude mcp add --scope user redvig -- ~/.redvig/bin/redvig mcp >/out/install.txt 2>&1
claude -p "$Q" --output-format stream-json --verbose --debug-file /out/debug.log --effort low --no-session-persistence \
  --allowedTools 'Bash,Read,Grep,Glob,Skill,mcp__redvig' >/out/events.jsonl 2>/out/stderr.txt""",
    "codex": """redvig install codex 2>/out/install.txt
[ -z "$LINES" ] || printf '%s\\n' "$LINES" > ~/.codex/AGENTS.md
RUST_LOG=codex_core=debug,codex_exec=debug codex exec --json --ephemeral --dangerously-bypass-approvals-and-sandbox "$Q" >/out/events.jsonl 2>/out/debug.log""",
}


def docker(*args, **more):
    return subprocess.run(["docker", *map(str, args)], check=True, capture_output=True, text=True, **more).stdout


def build(redvig):
    """The repository is the one of //cli:agent_calls_test."""
    with tempfile.TemporaryDirectory() as t:
        t = pathlib.Path(t)
        for name in ("Dockerfile", "codex.toml"):
            shutil.copy(HERE / name, t)
        shutil.copy(redvig, t / "redvig")
        text = (HERE.parents[1] / "cli/redvig/tests/agent_calls/repo.txt").read_text()
        for part in text.removeprefix("== ").split("\n== "):
            path, content = part.split("\n", 1)
            path = t / "repo" / path
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(content.rstrip("\n") + "\n")
        subprocess.run(["docker", "build", "-q", "-t", IMAGE, *(f"--build-arg={k}={v}" for k, v in VERSIONS.items()), str(t)], check=True)


def calls(events):
    """The calls of redvig and their results, over MCP or in the shell."""
    out, open_calls = [], {}
    for line in events.read_text().splitlines():
        try:
            event = json.loads(line)
        except ValueError:
            continue
        message = event.get("message")
        content = message.get("content") if isinstance(message, dict) else None
        for part in content if isinstance(content, list) else []:
            if part.get("type") == "tool_use":
                args = part["input"]
                open_calls[part["id"]] = args.get("command") or " ".join([part["name"].split("__")[-1], *map(str, args.get("args", []))])
            elif part.get("type") == "tool_result" and part["tool_use_id"] in open_calls:
                text = part["content"] if isinstance(part["content"], str) else "\n".join(p.get("text", "") for p in part["content"])
                out.append((open_calls[part["tool_use_id"]], text))
        item = event.get("item") or {}
        if event.get("type") == "item.completed" and item.get("type") == "command_execution":
            out.append((item["command"], item.get("aggregated_output", "")))
        if event.get("type") == "item.completed" and item.get("type") == "mcp_tool_call":
            args = item.get("arguments") or {}
            args = json.loads(args) if isinstance(args, str) else args
            result = item.get("result") or item.get("error") or {}
            text = "\n".join(p.get("text", "") for p in result.get("content") or []) or str(result.get("message", ""))
            out.append((" ".join([item["tool"], *map(str, args.get("args", []))]), text))
    return out


def main(mode, agent, what, out):
    out = pathlib.Path(out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    name = f"redvig-plugins-{os.getpid()}"
    model = name + "-model"
    record = json.loads(pathlib.Path(what).read_text()) if mode == "replay" else {"question": what}
    try:
        if mode == "replay":
            where = ["--network", "none", "--add-host", "model:127.0.0.1"]
        else:
            if subprocess.run(["docker", "network", "inspect", NETWORK], capture_output=True).returncode:
                docker("network", "create", "--internal", NETWORK)
            docker("create", "--name", model, "--network", NETWORK, "--network-alias", "model", "-e", "MODE=record",
                   "-e", "MODEL_URL", "-e", "MODEL_ID", IMAGE, "python3", "/model.py")
            docker("cp", HERE / "model.py", f"{model}:/model.py")
            docker("start", model)
            docker("network", "connect", "bridge", model)
            where = ["--network", NETWORK]
        docker("run", "-d", "--init", "--name", name, *where, "-e", "Q=" + record["question"], "-e", "LINES=" + os.environ.get("AGENTS_MD", ""),
               IMAGE, "sleep", "900")
        docker("exec", name, "mkdir", "-p", "/out")
        if mode == "replay":
            docker("exec", "-i", name, "sh", "-c", "cat > /tmp/record.json", input=json.dumps(record["answers"]))
            docker("cp", HERE / "model.py", f"{name}:/model.py")
            docker("exec", "-d", "-e", "MODE=replay", name, "python3", "/model.py")
            docker("exec", name, "python3", "-c", "import socket,time\nfor i in range(50):\n  try: socket.create_connection(('model',8000)); break\n  except OSError: time.sleep(.1)")
        code = subprocess.run(["docker", "exec", name, "timeout", "600", "sh", "-c", AGENTS[agent]], capture_output=True).returncode
        docker("cp", f"{name}:/out/.", out)
        server = name if mode == "replay" else model
        subprocess.run(["docker", "cp", f"{server}:/tmp/requests.jsonl", str(out)], capture_output=True)
        if mode == "record":
            docker("cp", f"{server}:/tmp/record.json", out)
            answers = json.loads((out / "record.json").read_text())
            (out / "record.json").write_text(json.dumps({"question": what, "answers": answers}, indent=1) + "\n")
    finally:
        subprocess.run(["docker", "rm", "-f", name, model], capture_output=True)
    made = calls(out / "events.jsonl")
    (out / "calls.txt").write_text("".join(f"$ {c}\n{t.rstrip()}\n\n" for c, t in made))
    print(f"{agent}: exit {code}, {len(made)} calls")
    for call, text in made:
        print(f"$ {call}\n{text.rstrip()}")
    return code


if __name__ == "__main__":
    if len(sys.argv) == 3 and sys.argv[1] == "build":
        sys.exit(build(sys.argv[2]))
    if len(sys.argv) != 5 or sys.argv[1] not in ("replay", "record") or sys.argv[2] not in AGENTS:
        sys.exit(__doc__)
    sys.exit(main(*sys.argv[1:]))
