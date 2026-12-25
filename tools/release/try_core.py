"""Runs a built core on its own platform: its version, a small search, and an MCP session.

Usage: python3 tools/release/try_core.py ARCHIVE_OR_BINARY VERSION
"""

import hashlib
import json
import os
import subprocess
import sys
import tarfile
import tempfile
import zipfile


def main(path, version):
    path = os.path.abspath(path)
    # Windows can hold the program for a moment after it ended.
    with tempfile.TemporaryDirectory(prefix="redvig try ", ignore_cleanup_errors=True) as tmp:
        core = path
        if path.endswith((".tar.gz", ".zip")):
            os.mkdir(f"{tmp}/core")
            if path.endswith(".zip"):
                with zipfile.ZipFile(path) as z:
                    z.extractall(f"{tmp}/core")
                core = f"{tmp}/core/redvig.exe"
            else:
                with tarfile.open(path) as t:
                    t.extractall(f"{tmp}/core", filter="data")
                core = f"{tmp}/core/redvig"
        os.makedirs(f"{tmp}/work/src")
        with open(f"{tmp}/work/src/a.txt", "w") as f:
            f.write("hay\nneedle 42\nhay\n")
        env = {**os.environ, "HOME": tmp, "USERPROFILE": tmp, "REDVIG_NO_UPDATE": "1", "REDVIG_NO_TELEMETRY": "1"}

        def run(*args, stdin=""):
            done = subprocess.run([core, *args], input=stdin, env=env, cwd=f"{tmp}/work", capture_output=True,
                                  text=True, encoding="utf-8", timeout=60)
            if done.returncode:
                sys.exit(f"FAIL: redvig {args[0]} exits with {done.returncode}: {done.stderr}")
            return done.stdout

        def expect(what, actual, expected):
            if actual != expected:
                sys.exit(f"FAIL: {what}: {actual!r}, expected {expected!r}")

        search = ["-In", "needle", "."]
        expect("--version", run("--version").strip(), version)
        expect("the search", run("rg", *search).splitlines(), ["2:needle 42"])

        frames = [
            {"id": 1, "method": "initialize", "params": {
                "protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": {"name": "try_core", "version": "1"}}},
            {"method": "notifications/initialized"},
            {"id": 2, "method": "tools/list"},
            {"id": 3, "method": "tools/call",
             "params": {"name": "rg", "arguments": {"args": search, "cwd": f"{tmp}/work"}}},
        ]
        out = run("mcp", stdin="".join(json.dumps({"jsonrpc": "2.0", **f}) + "\n" for f in frames))
        answers = {a["id"]: a.get("result") or sys.exit(f"FAIL: MCP answers {a}") for a in map(json.loads, out.splitlines())}
        expect("the MCP answers", sorted(answers), [1, 2, 3])
        expect("the MCP server", answers[1]["serverInfo"], {"name": "redvig", "version": version})
        expect("the MCP tools with rg", "rg" in [t["name"] for t in answers[2]["tools"]], True)
        expect("the MCP search", answers[3]["content"][0]["text"].splitlines(), ["2:needle 42"])
    with open(path, "rb") as f:
        print(f"OK: {os.path.basename(path)} runs here, SHA-256 {hashlib.sha256(f.read()).hexdigest()}")


main(*sys.argv[1:])
