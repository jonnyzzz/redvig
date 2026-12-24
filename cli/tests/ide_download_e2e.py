"""`redvig ide download` and `ide start` end to end (specs/intellij/plugin.md, § Getting an IDE).

Usage: ide_download_e2e.py WORK_DIR FIXTURE_CORE
WORK_DIR holds ca.crt, server.crt, and server.key. The feed and the archive come from a local HTTPS server.
"""

import fcntl
import hashlib
import http.server
import json
import os
import platform
import ssl
import subprocess
import sys
import threading
import time

work, core = sys.argv[1], os.path.abspath(sys.argv[2])
mac = platform.system() == "Darwin"
arm = platform.machine() in ("arm64", "aarch64")
key = ("macM1" if arm else "mac") if mac else ("linuxARM64" if arm else "linux")
end = ".dmg" if mac else ".tar.gz"
served, redirects, requests = {}, {}, []
go_on = threading.Event()  # cleared, it holds back the second half of an archive
go_on.set()


class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        path = self.path.split("?")[0]
        requests.append(self.path)
        body = served.get(path, b"")
        self.send_response(302 if path in redirects else 200 if path in served else 404)
        if path in redirects:
            self.send_header("Location", redirects[path])
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        half = len(body) // 2
        try:
            self.wfile.write(body[:half])
            if path.startswith("/cdn"):
                go_on.wait(60)
            self.wfile.write(body[half:])
        except OSError:
            pass  # curl was stopped


ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
ctx.load_cert_chain(f"{work}/server.crt", f"{work}/server.key")
server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
server.socket = ctx.wrap_socket(server.socket, server_side=True)
threading.Thread(target=server.serve_forever, daemon=True).start()
port = server.server_address[1]
host = f"localhost:{port}"
home = f"{work}/home one"
project = f"{work}/my project"
os.mkdir(home)
os.mkdir(project)


def make_archive():
    """A fake IDE whose launcher writes its arguments next to itself."""
    root = f"{work}/image"
    base = f"{root}/Fake.app/Contents" if mac else f"{root}/fake-299"
    info, launcher = (f"{base}/Resources", f"{base}/MacOS/fake") if mac else (base, f"{base}/bin/fake")
    os.makedirs(info)
    os.makedirs(os.path.dirname(launcher))
    with open(f"{info}/product-info.json", "w") as f:
        json.dump({"name": "RubyMine", "version": "2099.1", "buildNumber": "299.1.2", "productCode": "RM",
                   "dataDirectoryName": "RedvigFake2099.1",
                   "launch": [{"launcherPath": "../MacOS/fake" if mac else "bin/fake"}]}, f)
    with open(launcher, "w") as f:
        f.write('#!/bin/sh\necho "$$ $1" > "$0.tmp"\nmv "$0.tmp" "$0.started"\nsleep 5\n')
    os.chmod(launcher, 0o755)
    os.symlink("product-info.json", f"{info}/link")
    archive = f"{work}/fake{end}"
    if mac:
        with open(f"{base}/Info.plist", "w") as f:
            f.write('<plist version="1.0"><dict><key>CFBundleExecutable</key><string>fake</string>'
                    '<key>CFBundleIdentifier</key><string>dev.redvig.test.fake</string>'
                    '<key>CFBundlePackageType</key><string>APPL</string><key>LSUIElement</key><true/></dict></plist>')
        subprocess.run(["codesign", "-s", "-", f"{root}/Fake.app"], check=True, capture_output=True)
        # Unlike `create`, this mounts nothing.
        subprocess.run(["hdiutil", "makehybrid", "-quiet", "-hfs", "-o", archive, root], check=True)
    else:
        subprocess.run(["tar", "-czf", archive, "-C", root, "fake-299"], check=True)
    return open(archive, "rb").read()


archive = make_archive()


def serve(**changes):
    file = {"link": f"https://{host}/fake{end}", "size": len(archive),
            "checksumLink": f"https://{host}/fake{end}.sha256", **changes}
    release = {"version": "2099.1", "build": "299.1.2", "downloads": {key: file}}
    served.clear()
    redirects.clear()
    requests.clear()
    served["/products/releases"] = json.dumps({"RM": [release]}).encode()
    served[f"/fake{end}.sha256"] = f"{hashlib.sha256(archive).hexdigest()} *fake{end}\n".encode()
    # As on JetBrains' servers, the file itself is on another path.
    redirects[f"/fake{end}"] = f"https://{host}/cdn/fake{end}?Signature=1"
    served[f"/cdn/fake{end}"] = archive


env = {"HOME": home, "PATH": "/usr/bin:/bin", "DISPLAY": ":99", "REDVIG_TEST_IDE_HOST": host,
       "REDVIG_TEST_IDE_CA": f"{work}/ca.crt"}
ides = f"{home}/.redvig/ides"
target = f"{ides}/RM-299.1.2"
ide = f"{target}/Fake.app" if mac else f"{target}/fake-299"


def redvig(*args, code=0):
    done = subprocess.run([core, "ide", *args], stdin=subprocess.DEVNULL, capture_output=True, text=True, env=env,
                          cwd=work)
    assert done.returncode == code, (args, done)
    return done


def fails(text):
    error = redvig("download", "rubymine", code=1).stderr
    assert text in error, (text, error)
    assert os.listdir(ides) == [".lock"], os.listdir(ides)


def test_refuses_what_it_cannot_trust():
    serve()
    served[f"/cdn/fake{end}"] = archive[:-1] + bytes([archive[-1] ^ 1])
    fails("the download is damaged")
    serve(link=f"https://127.0.0.1:{port}/cdn/fake{end}")
    fails("refused")
    assert len(requests) == 1
    serve()
    redirects[f"/fake{end}"] = f"https://127.0.0.1:{port}/cdn/fake{end}"
    fails("not a JetBrains server")
    assert not any(r.startswith("/cdn") for r in requests), requests
    serve(size=len(archive) - 1)
    fails("cannot download")
    serve(size=10**17)
    fails("free disk space")
    assert len(requests) == 1, "nothing but the feed before the check of the disk"
    serve()
    del served[f"/cdn/fake{end}"]
    fails("404")
    assert "unknown product" in redvig("download", "eclipse", code=2).stderr


def test_cancelling_the_call_stops_the_download():
    serve()
    go_on.clear()
    p = subprocess.Popen([core, "mcp"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, env=env)
    call = {"jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": "ide", "arguments": {"args": ["download", "rubymine"]}}}
    p.stdin.write(json.dumps(call) + "\n")
    p.stdin.flush()
    limit = time.time() + 20
    while not any(r.startswith("/cdn") for r in requests):
        assert time.time() < limit, requests
        time.sleep(0.05)
    out, _ = p.communicate('{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":1}}\n', timeout=20)
    go_on.set()
    assert (p.returncode, out) == (0, "") and os.listdir(ides) == [".lock"], (p.returncode, out, os.listdir(ides))


def test_downloads_once():
    serve()
    os.makedirs(f"{ides}/.tmp.1/new")  # a download that was killed
    done = redvig("download", "RubyMine")
    assert f"RubyMine 2099.1 (build 299.1.2) is in {ide}\n" in done.stdout and "only the user answers" in done.stdout
    order = [done.stderr.index(t) for t in ["GB to download from", "downloaded 100%", "SHA-256 verified"]]
    assert order == sorted(order), done.stderr
    assert "code=RM&latest=true&type=release" in requests[0]
    assert sorted(os.listdir(ides)) == [".lock", "RM-299.1.2"]
    launcher = f"{ide}/Contents/MacOS/fake" if mac else f"{ide}/bin/fake"
    assert os.access(launcher, os.X_OK)
    assert os.path.islink(f"{ide}/Contents/Resources/link" if mac else f"{ide}/link")
    if mac:
        subprocess.run(["codesign", "--verify", "--strict", ide], check=True)
    requests.clear()
    assert "already installed" in redvig("download", "rubymine").stdout and len(requests) == 1


def test_one_download_at_a_time():
    with open(f"{ides}/.lock") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        assert "still running" in redvig("download", "rubymine", code=1).stderr


def test_start():
    # Always by its path: this machine may have real IDEs.
    launcher = f"{ide}/Contents/MacOS/fake" if mac else f"{ide}/bin/fake"
    done = redvig("start", ide, "my project")
    assert "is starting from" in done.stdout and "ide install" in done.stdout
    limit = time.time() + 20
    while not os.path.exists(f"{launcher}.started"):
        assert time.time() < limit, "the IDE did not start"
        time.sleep(0.05)
    pid, opened = open(f"{launcher}.started").read().strip().split(" ", 1)
    assert opened == os.path.realpath(project), opened
    os.kill(int(pid), 0)  # it outlives redvig
    assert "not an IDE" in redvig("start", f"{work}/nothing", code=2).stderr
    if not mac:
        del env["DISPLAY"]
        assert "no display" in redvig("start", ide, code=1).stderr


tests = [f for name, f in list(globals().items()) if name.startswith("test_")]
for test in tests:
    begin = time.time()
    test()
    print(f"ok {test.__name__} ({time.time() - begin:.1f} s)", flush=True)
print(f"OK: {len(tests)} IDE download tests")
