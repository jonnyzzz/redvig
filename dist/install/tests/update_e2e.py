"""Update end to end (specs/distribution/test-strategy.md): real `redvig mcp`, real installer, local HTTPS.

Usage: update_e2e.py WORK_DIR CORE SIGNER INSTALLGEN TEMPLATE_SH TEMPLATE_PS PLATFORM
WORK_DIR holds the certificates and fixtures/ made by fixture-env.sh.
"""

import hashlib
import http.server
import json
import os
import signal
import ssl
import subprocess
import sys
import tempfile
import threading
import time

work, core, signer, installgen, template_sh, template_ps, platform = sys.argv[1:]
fixtures = os.path.join(work, "fixtures")
served = {}
requests = []


class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        requests.append(self.path)
        body = served.get(self.path.split("?")[0].lstrip("/"))
        self.send_response(200 if body is not None else 404)
        self.send_header("Content-Length", str(len(body or b"")))
        self.end_headers()
        self.wfile.write(body or b"")


ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
ctx.load_cert_chain(f"{work}/server.crt", f"{work}/server.key")
server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
server.socket = ctx.wrap_socket(server.socket, server_side=True)
threading.Thread(target=server.serve_forever, daemon=True).start()
base = f"https://127.0.0.1:{server.server_address[1]}"
archive = next(f for f in os.listdir(fixtures) if platform in f)
served[archive] = open(f"{fixtures}/{archive}", "rb").read()


def wait(what, condition, seconds=20):
    end = time.time() + seconds
    while time.time() < end:
        if condition():
            return
        time.sleep(0.02)
    raise AssertionError(f"timeout: {what}")


def render(label, path="", sha=None):
    """A real release script. The label only changes its version, and so its ID."""
    rows = {}
    for p in ["linux-x64", "linux-arm64", "macos-arm64", "windows-x64", "windows-arm64"]:
        win = p.startswith("windows")
        real = p == platform
        rows[p] = [{
            "id": "redvig", "version": label, "url": f"{base}/{path}{archive}" if real else f"https://example.com/{p}",
            "sha256": sha or hashlib.sha256(served[archive]).hexdigest() if real else "0" * 64,
            "size": len(served[archive]) if real else 0,
            "format": "zip" if win else "tar.gz", "path": "redvig.exe" if win else "redvig",
        }]
    out = tempfile.mkdtemp(dir=work)
    with open(f"{out}/modules.json", "w") as f:
        json.dump({"platforms": rows}, f)
    subprocess.run([installgen, "render", "--version", label, "--modules", f"{out}/modules.json", "--template-sh",
                    template_sh, "--template-ps", template_ps, "--out-sh", f"{out}/install.sh", "--out-ps",
                    f"{out}/install.ps1"], check=True)
    return open(f"{out}/install.sh", "rb").read()


def custom(body):
    """A script with a valid ID and the given body: for hanging and probing installers."""
    text = f"#!/bin/sh\n# redvig-release: script=install.sh script-id=@\n{body}\nexit 0\n: REDVIG_INSTALL_SCRIPT_ID='@'\n"
    zeroed = text.replace("@", "0" * 64)
    return text.replace("@", hashlib.sha256(zeroed.encode()).hexdigest()).encode()


def script_id(script):
    return script.split(b"\n")[1].split(b"script-id=")[1].decode()


def serve(script, seed=1):
    path = os.path.join(tempfile.mkdtemp(dir=work), "install.sh")
    with open(path, "wb") as f:
        f.write(script)
    subprocess.run([signer, "sign", str(seed), path], check=True)
    served["install.sh"], served["install.sh.sig"] = script, open(path + ".sig", "rb").read()


keys = f"{work}/keys"
with open(keys, "w") as f:
    f.write(subprocess.run([signer, "public", "1"], check=True, capture_output=True, text=True).stdout)


class Home:
    def __init__(self, first):
        self.path = os.path.join(tempfile.mkdtemp(dir=work), "home one")  # a home with a space
        os.mkdir(self.path)
        script = os.path.join(self.path, "first.sh")
        with open(script, "wb") as f:
            f.write(first)
        done = subprocess.run(["/bin/sh", script], stdin=subprocess.DEVNULL, capture_output=True, text=True,
                              env={"HOME": self.path, "PATH": "/usr/bin:/bin:/usr/sbin:/sbin", "SHELL": "/bin/sh",
                                   "CURL_CA_BUNDLE": f"{work}/ca.crt"})
        assert done.returncode == 0, done.stderr
        assert self.active() == script_id(first)

    def file(self, name):
        return os.path.join(self.path, ".redvig", name)

    def active(self):
        line = next(l for l in open(self.file("bin/redvig")) if "redvig installer id:" in l)
        return line.split("id:")[1].strip()

    def logs(self):
        return os.listdir(self.file("logs")) if os.path.isdir(self.file("logs")) else []


class Mcp:
    def __init__(self, home, deadline_ms=20000, interval_ms=100, **extra):
        env = {"HOME": home.path, "PATH": "/usr/bin:/bin", "REDVIG_TEST_UPDATE_URL": base,
               "REDVIG_TEST_UPDATE_CA": f"{work}/ca.crt", "REDVIG_TEST_UPDATE_KEYS": keys,
               "REDVIG_TEST_UPDATE_INTERVAL_MS": str(interval_ms), "REDVIG_TEST_UPDATE_DEADLINE_MS": str(deadline_ms),
               **extra}
        self.p = subprocess.Popen([home.file("bin/redvig"), "mcp"], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                  stderr=subprocess.PIPE, env=env, text=True)
        self.frames, self.err = [], []
        self.threads = [threading.Thread(target=self.read, args=a, daemon=True)
                        for a in [(self.p.stdout, self.frames, json.loads), (self.p.stderr, self.err, str)]]
        for t in self.threads:
            t.start()

    @staticmethod
    def read(stream, to, parse):
        for line in stream:
            to.append(parse(line))  # a line on stdout that is not a frame breaks the reader

    def call(self, method, params=None):
        ident = f"{method}-{time.time()}"
        self.p.stdin.write(json.dumps({"jsonrpc": "2.0", "id": ident, "method": method, "params": params or {}}) + "\n")
        self.p.stdin.flush()
        wait(f"answer to {method}", lambda: any(f.get("id") == ident for f in self.frames), 5)
        return next(f for f in self.frames if f.get("id") == ident)

    def notices(self):
        return [f for f in self.frames if f.get("method") == "notifications/message"]

    def stderr(self):
        return "".join(self.err)

    def close(self):
        self.p.stdin.close()
        assert self.p.wait(5) == 0
        for t in self.threads:
            t.join(5)


def checks(n=2):
    """Waits until n more whole checks have downloaded the script."""
    start = len(requests)
    wait(f"{n} checks", lambda: sum(r.startswith("/install.sh?") for r in requests[start:]) >= n)


a, b = render("1.a"), render("1.b")


def test_installs_a_signed_update_once():
    home = Home(a)
    serve(b)
    start = len(requests)
    mcp = Mcp(home)
    assert mcp.call("initialize")["result"]["capabilities"] == {"tools": {}, "logging": {}}
    wait("the update", lambda: home.active() == script_id(b))
    wait("the notice", lambda: mcp.notices())
    checks()
    mcp.call("ping")
    mcp.close()
    text = "redvig 1.b is installed - restart your agent session to use it."
    # The label in the launcher is the core's own version; both scripts ship the same core here.
    assert len(mcp.notices()) == 1, mcp.notices()
    params = mcp.notices()[0]["params"]
    assert (params["level"], params["logger"]) == ("notice", "redvig")
    assert params["data"].endswith(text.split("is installed")[1]) and mcp.stderr().count("is installed") == 1
    assert len(home.logs()) == 1, "installed once, then skipped"
    names = [r.split("?")[0] for r in requests[start:] if r.startswith("/install")]
    assert names[:2] == ["/install.sh.sig", "/install.sh"] and all("?" in r for r in requests[start:start + 2])
    # Finished checks clean up; only the check that closing the session cut off may leave its directory.
    assert len([f for f in os.listdir(home.file("update")) if f != "update.lock"]) <= 1
    # A new session starts from B: nothing to install, nothing to say.
    mcp = Mcp(home)
    checks()
    mcp.close()
    assert not mcp.notices() and len(home.logs()) == 1
    # Rollback is accepted by design: an older signed script has another ID.
    serve(a)
    mcp = Mcp(home)
    wait("the rollback", lambda: home.active() == script_id(a))
    mcp.close()


def test_same_label_with_new_content():
    home = Home(a)
    serve(render("1.a", sha="1" * 64))
    mcp = Mcp(home)
    wait("the failed install", lambda: "update check failed" in mcp.stderr())
    assert home.active() == script_id(a), "a failed install must keep the old launcher"
    fixed = render("1.a", path="moved/")
    assert script_id(fixed) != script_id(a)
    serve(fixed)
    wait("the update", lambda: home.active() == script_id(fixed))
    mcp.close()


def test_never_runs_an_untrusted_script():
    home = Home(a)
    marker = f"{home.path}/ran"
    evil = custom(f"touch '{marker}'")
    serve(evil, seed=2)
    unknown_key = dict(served)
    serve(evil)
    tampered = {**served, "install.sh": evil.replace(b"exit 0", b"exit 1")}
    unsigned = {**served, "install.sh.sig": b""}
    swapped = {**served, "install.sh": b}
    for case in [unknown_key, tampered, unsigned, swapped]:
        served.update(case)
        mcp = Mcp(home)
        wait("the rejection", lambda: "update check failed" in mcp.stderr())
        mcp.close()
        assert not os.path.exists(marker) and home.active() == script_id(a) and not home.logs()


def test_off_switches_make_no_request():
    home = Home(a)
    serve(b)
    open(home.file("no-update"), "w").close()
    start = len(requests)
    one = Mcp(home)
    time.sleep(0.5)
    one.close()
    os.remove(home.file("no-update"))
    two = Mcp(home, REDVIG_NO_UPDATE="YES")
    time.sleep(0.5)
    two.close()
    assert requests[start:] == [] and home.active() == script_id(a)


def test_log_level_moves_the_notice_to_stderr():
    home = Home(a)
    serve(custom("exit 1"))
    mcp = Mcp(home, interval_ms=300)
    assert "error" in mcp.call("logging/setLevel", {"level": "loud"})
    assert mcp.call("logging/setLevel", {"level": "error"})["result"] == {}
    serve(b)
    wait("the notice", lambda: "is installed" in mcp.stderr())
    mcp.close()
    assert not mcp.notices()


def test_installer_environment_is_clean():
    home = Home(a)
    out = f"{home.path}/env"
    serve(custom(f"env > '{out}.tmp'; pwd >> '{out}.tmp'; mv '{out}.tmp' '{out}'"))
    decoys = f"{home.path}/decoys"
    os.mkdir(decoys)
    for tool in ["curl", "tar", "sh"]:
        with open(f"{decoys}/{tool}", "w") as f:
            f.write(f"#!/bin/sh\ntouch '{home.path}/decoy-ran'\n")
        os.chmod(f"{decoys}/{tool}", 0o755)
    mcp = Mcp(home, PATH=f"{decoys}:/usr/bin:/bin", TAR_OPTIONS="--evil", LC_ALL="C")
    wait("the installer", lambda: os.path.exists(out))
    mcp.close()
    env = open(out).read()
    assert "PATH=/usr/bin:/bin:/usr/sbin:/sbin\n" in env and "REDVIG_UPDATE=1\n" in env and "LC_ALL=C\n" in env
    assert "TAR_OPTIONS" not in env and "REDVIG_TEST" not in env and "/.redvig/update\n" in env
    assert not os.path.exists(f"{home.path}/decoy-ran")


def alive(pid):
    state = subprocess.run(["ps", "-o", "stat=", "-p", str(pid)], capture_output=True, text=True).stdout.strip()
    return bool(state) and not state.startswith("Z")


def test_deadline_kills_the_whole_tree():
    home = Home(a)
    pids = f"{home.path}/pids"
    # The child exits, so the grandchild is an orphan when the deadline comes.
    serve(custom(f"(sleep 300 & echo $! >> '{pids}')\necho $$ >> '{pids}'\nsleep 300"))
    mcp = Mcp(home, deadline_ms=700, interval_ms=100)
    wait("a retry after the deadline", lambda: os.path.exists(pids) and len(open(pids).read().split()) >= 4)
    first = open(pids).read().split()[:2]
    assert not any(alive(p) for p in first), "the first installer was still alive when the next one started"
    mcp.call("ping")
    open(home.file("no-update"), "w").close()
    wait("the last installer to end", lambda: not any(alive(p) for p in open(pids).read().split()))
    mcp.close()
    assert home.active() == script_id(a)


def test_update_survives_the_agent():
    home = Home(a)
    started = f"{home.path}/started"
    real = f"{work}/real-b.sh"
    with open(real, "wb") as f:
        f.write(b)
    slow = custom(f"echo x >> '{started}'\nsleep 1.5\n/bin/sh '{real}'")
    serve(slow)
    mcp = Mcp(home)
    wait("the installer", lambda: os.path.exists(started))
    mcp.p.send_signal(signal.SIGKILL)
    mcp.p.wait()
    # The supervisor still holds the lock, so a second session starts nothing.
    other = Mcp(home)
    checks(1)
    assert open(started).read() == "x\n" and home.active() == script_id(a)
    wait("the orphaned update", lambda: home.active() == script_id(b))
    wait("the notice in the other session", lambda: other.notices())
    other.close()


tests = [f for name, f in list(globals().items()) if name.startswith("test_")]
for test in tests:
    begin = time.time()
    test()
    print(f"ok {test.__name__} ({time.time() - begin:.1f} s)", flush=True)
print(f"OK: {len(tests)} update tests")
