"""The usage event end to end (specs/cli/telemetry.md): real `redvig mcp` sessions, and a local HTTPS server.

Usage: telemetry_e2e.py WORK_DIR FIXTURE_CORE SHIPPED_CORE PRIVACY_PAGE SPEC
WORK_DIR holds ca.crt, server.crt, and server.key. No request leaves this computer.
"""

import http.server
import json
import os
import platform
import re
import socket
import ssl
import subprocess
import sys
import tempfile
import threading
import time

work, core, shipped, page, spec = [os.path.abspath(a) for a in sys.argv[1:]]
DAY = 20800
requests = []
answer = 200
NOTICE = "REDVIG_ANALYTICS=0 or DO_NOT_TRACK=1. https://redvig.dev/privacy/\n"
go_on = threading.Event()  # cleared, the server takes a request and does not answer
go_on.set()


class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        body = self.rfile.read(int(self.headers["Content-Length"]))
        requests.append((self.path, {k.lower(): v for k, v in self.headers.items()}, json.loads(body)))
        go_on.wait(30)
        try:
            self.send_response(answer)
            # A redirect must not take the event to another place.
            if answer == 307:
                self.send_header("Location", "/elsewhere")
            self.send_header("Content-Length", "2")
            self.end_headers()
            self.wfile.write(b"{}")
        except OSError:
            pass  # curl gave up

    def do_GET(self):
        requests.append((self.path, {}, None))
        self.send_error(404)


ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
ctx.load_cert_chain(f"{work}/server.crt", f"{work}/server.key")
server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
server.socket = ctx.wrap_socket(server.socket, server_side=True)
threading.Thread(target=server.serve_forever, daemon=True).start()
URL = f"https://localhost:{server.server_address[1]}/i/v0/e/"


def wait(what, condition, seconds=10):
    end = time.time() + seconds
    while time.time() < end:
        if condition():
            return
        time.sleep(0.01)
    raise AssertionError(f"timeout: {what}")


class Home:
    def __init__(self):
        self.path = os.path.join(tempfile.mkdtemp(dir=work), "home one")  # a home with a space
        os.makedirs(self.file(""))

    def file(self, name):
        return os.path.join(self.path, ".redvig", name)

    def state(self):
        try:
            with open(self.file("telemetry/state.json")) as f:
                return json.load(f)
        except FileNotFoundError:
            return {}

    def env(self, day, **extra):
        return {"HOME": self.path, "PATH": "/usr/bin:/bin", "REDVIG_TEST_TELEMETRY_URL": URL,
                "REDVIG_TEST_TELEMETRY_CA": f"{work}/ca.crt", "REDVIG_TEST_TELEMETRY_DAY": str(day), **extra}


    def run(self, *args, day=DAY, binary=core, **extra):
        return subprocess.run([binary, *args], env=self.env(day, **extra), cwd=work, capture_output=True, text=True,
                              stdin=subprocess.DEVNULL, timeout=10)


class Mcp:
    """One session of the server. Every line on its stdout has to be an answer."""

    def __init__(self, home, day, binary=core, **extra):
        self.p = subprocess.Popen([binary, "mcp"], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                  stderr=subprocess.PIPE, env=home.env(day, **extra), text=True)

    def ping(self):
        begin = time.time()
        self.p.stdin.write('{"jsonrpc":"2.0","id":1,"method":"ping"}\n')
        self.p.stdin.flush()
        assert json.loads(self.p.stdout.readline()) == {"jsonrpc": "2.0", "id": 1, "result": {}}
        assert time.time() - begin < 2, "a late answer"

    def call(self, tool, *args):
        self.p.stdin.write(json.dumps({"jsonrpc": "2.0", "id": 2, "method": "tools/call",
                                       "params": {"name": tool, "arguments": {"args": args, "cwd": work}}}) + "\n")
        self.p.stdin.flush()
        return json.loads(self.p.stdout.readline())

    def close(self, notice=True):
        begin = time.time()
        out, err = self.p.communicate(timeout=10)
        assert (self.p.returncode, out) == (0, ""), (self.p.returncode, out, err)
        # It says at the start that it is on, and how to turn it off. Nothing else.
        assert err.endswith(NOTICE) and err.count("\n") == 2 if notice else err == "", err
        assert time.time() - begin < 2, "a late exit"


def session(home, day, **extra):
    """A whole session, which ends after it has recorded its day."""
    mcp = Mcp(home, day, **extra)
    mcp.ping()
    wait("the recorded day", lambda: home.state().get("seen", 0) >= day)
    # A request that is due starts right after that. One that is not due never comes.
    time.sleep(0.3)
    mcp.close()


def sent(count):
    wait(f"{count} events", lambda: len(requests) >= count)
    time.sleep(0.3)
    assert len(requests) == count, requests
    return requests[-1] if requests else None


def example(path):
    """The event that a document shows."""
    with open(path, encoding="utf-8") as f:
        text = f.read()
    found = re.findall(r'\{\s*"api_key".*?\n\}', text, re.S)
    assert len(found) == 1, f"{path} shows {len(found)} events"
    return json.loads(found[0])


def test_the_first_event_on_the_second_day():
    home = Home()
    mcp = Mcp(home, DAY)
    for _ in range(3):
        assert not mcp.call("ls", ".")["result"]["isError"]
    assert mcp.call("cat", "secret-name")["result"]["isError"]
    assert "error" in mcp.call("secret-tool")
    mcp.close()
    assert home.state()["calls"] == {"mcp_ls": [3, 0], "mcp_cat": [1, 1]}, home.state()
    session(home, DAY)
    sent(0)
    session(home, DAY + 1)
    path, headers, body = sent(1)
    version = subprocess.run([core, "--version"], capture_output=True, text=True, check=True).stdout
    system = {"Darwin": "macos", "Linux": "linux"}[platform.system()]
    cpu = "arm64" if platform.machine() in ("arm64", "aarch64") else "x64"
    ident = home.state()["id"]
    assert re.fullmatch(r"[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}", ident), ident
    expected = {
        "api_key": "phc_IPtbjwwy9YIGg0YNHNxYBePijvTvHEcKAjohah6obYW",
        "event": "redvig_active",
        "distinct_id": ident,
        "properties": {
            "version": version,
            "platform": f"{system}-{cpu}",
            "days": 2,
            "mcp_ls": 3,
            "mcp_ls_failed": 0,
            "mcp_cat": 1,
            "mcp_cat_failed": 1,
            "$process_person_profile": False,
            "$geoip_disable": True,
        },
    }
    assert body == expected, body
    del headers["host"], headers["content-length"]
    assert (path, headers) == ("/i/v0/e/", {"user-agent": "redvig", "accept": "*/*", "content-type": "application/json"})

    # The privacy policy and the spec show the same event, with other values.
    for document in [page, spec]:
        shown = example(document)
        shown["distinct_id"] = ident
        # The commands differ. There are two numbers for each.
        def split(event):
            calls = {k: v for k, v in event["properties"].items() if k.startswith(("mcp_", "cli_"))}
            names = {k.removesuffix("_failed") for k in calls}
            assert names and len(calls) == 2 * len(names) and all(type(v) is int for v in calls.values()), calls
            return {**event, "properties": {k: v for k, v in event["properties"].items() if k not in calls}}
        shown, real = split(shown), split(expected)
        for name in ["version", "platform", "days"]:
            assert type(shown["properties"][name]) is type(expected["properties"][name]), document
            shown["properties"][name] = expected["properties"][name]
        assert shown == real, f"{document} shows another event: {shown}"

    # Then once a week.
    for day in range(DAY + 1, DAY + 8):
        session(home, day)
    sent(1)
    session(home, DAY + 8)
    assert sent(2)[2]["properties"]["days"] == 7 and requests[1][2]["distinct_id"] == ident


def test_parallel_sessions_send_one():
    home = Home()
    for day in [DAY, DAY + 1, DAY + 8]:
        sessions = [Mcp(home, day) for _ in range(12)]
        for mcp in sessions:
            mcp.ping()
        wait("the recorded day", lambda: home.state().get("seen", 0) >= day)
        time.sleep(0.5)
        for mcp in sessions:
            mcp.close()
    sent(2)


def test_off():
    home = Home()
    container = os.path.join(home.path, "container")
    open(container, "w").close()
    switches = [{"DO_NOT_TRACK": "1"}, {"DO_NOT_TRACK": "true"}, {"REDVIG_ANALYTICS": "0"}, {"CI": "true"},
                {"KUBERNETES_SERVICE_HOST": "10.0.0.1"}, {"REDVIG_TEST_TELEMETRY_CONTAINER": container}]
    open(home.file("no-telemetry"), "w").close()

    def off(**extra):
        for day in [DAY, DAY + 1]:
            mcp = Mcp(home, day, **extra)
            mcp.ping()
            mcp.call("ls", ".")
            time.sleep(0.2)
            mcp.close(notice=False)
        done = home.run("ls", ".", **extra)
        assert (done.returncode, done.stderr) == (0, ""), done
        assert not os.path.exists(home.file("telemetry")), extra

    off()
    os.remove(home.file("no-telemetry"))
    for switch in switches:
        off(**switch)
    # A build that is not a release has no server to send to.
    off(binary=shipped)
    # Off after an event was due: no request, and the state stays as it is.
    session(home, DAY)
    before = home.state()
    mcp = Mcp(home, DAY + 1, DO_NOT_TRACK="1")
    mcp.ping()
    time.sleep(0.3)
    mcp.close(notice=False)
    assert home.state() == before
    sent(0)
    # The switch of the updates is another one.
    open(home.file("no-update"), "w").close()
    session(home, DAY + 1, REDVIG_NO_UPDATE="1")
    sent(1)


def test_other_commands_record_nothing():
    home = Home()
    for args in [["--version"], ["--help"], ["mcp", "extra"], ["install"], ["unknown"]]:
        subprocess.run([core, *args], env=home.env(DAY), cwd=home.path, capture_output=True, stdin=subprocess.DEVNULL)
    time.sleep(0.2)
    assert not os.path.exists(home.file("telemetry"))
    sent(0)


def test_the_command_line():
    home = Home()
    first = home.run("ls", ".")
    # The notice comes once, and never on the standard output.
    assert first.stderr.endswith(NOTICE) and first.stderr.count("\n") == 2, first
    plain = home.run("ls", ".", REDVIG_ANALYTICS="0")
    again = home.run("ls", ".")
    assert (first.stdout, first.returncode, again.stderr) == (plain.stdout, 0, "") and again.stdout == plain.stdout
    assert home.run("rg", "no-such-text", "server.crt").returncode == 1
    assert home.run("cat", "secret-name").returncode == 1
    counted = {"cli_ls": [2, 0], "cli_rg": [1, 0], "cli_cat": [1, 1]}
    assert home.state()["calls"] == counted, home.state()
    sent(0)
    # Many at once: none is lost, and one of them sends the event. The server and the commands count together.
    mcp = Mcp(home, DAY + 1)
    mcp.ping()
    wait("the event", lambda: len(requests) == 1)
    assert requests[0][2]["properties"]["cli_ls"] == 2, requests
    commands = [subprocess.Popen([core, "ls", "."], env=home.env(DAY + 8), cwd=work, stdin=subprocess.DEVNULL,
                                 stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True) for _ in range(24)]
    for command in commands:
        assert (command.communicate(timeout=10)[1], command.returncode) == ("", 0)
    mcp.close()
    event = sent(2)[2]["properties"]
    assert event["cli_ls"] + home.state()["calls"].get("cli_ls", [0])[0] == 24, (event, home.state())
    # A command waits for no server.
    go_on.clear()
    begin = time.time()
    assert home.run("ls", ".", day=DAY + 15).returncode == 0
    assert time.time() - begin < 1, "a late exit"
    wait("the request", lambda: len(requests) == 3)
    go_on.set()
    assert home.state()["sent"] == DAY + 15


def test_a_hanging_server_delays_nothing():
    home = Home()
    session(home, DAY)
    go_on.clear()
    mcp = Mcp(home, DAY + 1)
    wait("the request", lambda: requests)
    mcp.ping()
    # Everybody on the computer can read the arguments of a process.
    curl = [line for line in subprocess.run(["ps", "-axo", "args"], capture_output=True, text=True).stdout.splitlines()
            if URL in line]
    assert len(curl) == 1 and "phc_" not in curl[0] and home.state()["id"] not in curl[0], curl
    mcp.close()
    # Nobody knows if the server has the event, so it counts as sent.
    session(home, DAY + 2)
    go_on.set()
    session(home, DAY + 7)
    sent(1)
    session(home, DAY + 8)
    sent(2)


def test_after_a_failure():
    global answer
    home = Home()
    session(home, DAY)
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        closed = f"https://localhost:{s.getsockname()[1]}/"
    mcp = Mcp(home, DAY + 1, REDVIG_TEST_TELEMETRY_URL=closed)
    mcp.ping()
    wait("the failure", lambda: home.state().get("tried") == DAY + 1)
    mcp.close()
    # The server never got it: the next try is on the next day.
    session(home, DAY + 1)
    sent(0)
    session(home, DAY + 2)
    assert sent(1)[2]["properties"]["days"] == 3
    # The server answered: no other try in this week, whatever the answer was.
    for day, code in [(DAY + 9, 500), (DAY + 16, 307)]:
        answer = code
        count = len(requests)
        session(home, day)
        session(home, day + 1)
        sent(count + 1)
    answer = 200


def test_a_clock_that_goes_back():
    home = Home()
    for day in [DAY, DAY + 1]:
        session(home, day)
    sent(1)
    before = home.state()
    for day in [DAY - 30, DAY - 20, DAY]:
        mcp = Mcp(home, day)
        mcp.ping()
        time.sleep(0.2)
        mcp.close()
    assert home.state() == before
    sent(1)


tests = [f for name, f in list(globals().items()) if name.startswith("test_")]
for test in tests:
    begin = time.time()
    requests.clear()
    test()
    print(f"ok {test.__name__} ({time.time() - begin:.1f} s)", flush=True)
print(f"OK: {len(tests)} telemetry tests")
