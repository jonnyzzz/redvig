"""Tests of the release checks, with small made-up binaries and a local HTTPS server.

Usage: release_test.py PACKAGER LICENSE_FILE RELEASE_YML
"""

import glob
import hashlib
import http.server
import io
import json
import os
import re
import shutil
import ssl
import struct
import subprocess
import sys
import tarfile
import tempfile
import threading
import unittest
import zipfile

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import binary_format  # noqa: E402
import check_archives  # noqa: E402

PACKAGER, LICENSE_FILE, WORKFLOW = map(os.path.abspath, sys.argv[1:4])
VERSION = "0.7.1-gtest"


def elf(machine=62, sections=(), needed=False, interpreter=False):
    """An ELF file with one loaded segment, which maps the file at address 0."""
    body = bytearray(0x400)
    body[0x300:0x310] = b"\0libc.so.6\0/ld\0\0"
    segments = [(1, 0, 0x400)]
    if needed:
        struct.pack_into("<6Q", body, 0x200, 5, 0x300, 1, 1, 0, 0)
        segments.append((2, 0x200, 48))
    if interpreter:
        segments.append((3, 0x30B, 4))
    names, headers = b"\0.shstrtab\0", [(0, 0), (1, 3)]
    for name, kind in sections:
        headers.append((len(names), kind))
        names += name.encode() + b"\0"
    body += names
    struct.pack_into("<6sxxxxxxxxxxHHIQQQIHHHHHH", body, 0, b"\x7fELF\x02\x01", 2, machine, 1, 0, 64, len(body), 0, 64,
                     56, len(segments), 64, len(headers), 1)
    for i, (kind, offset, size) in enumerate(segments):
        struct.pack_into("<IIQQQQQQ", body, 64 + i * 56, kind, 4, offset, offset, offset, size, size, 8)
    for name, kind in headers:
        body += struct.pack("<IIQQQQIIQQ", name, kind, 0, 0, 0x400 if kind == 3 else 0, len(names), 0, 0, 1, 0)
    return bytes(body)


def macho(cpu=0x0100000C, library="/usr/lib/libSystem.B.dylib", symbols=(), signed=True, flags=2):
    """A Mach-O program; symbols are (name, n_type)."""
    name = library.encode().ljust(48, b"\0")
    names, table = b"\0", b""
    for symbol, kind in (("__mh_execute_header", 0x0F), ("_malloc", 0x01), *symbols):
        table += struct.pack("<IBBHQ", len(names), kind, 0, 0, 0)
        names += symbol.encode() + b"\0"
    commands = 72 + 24 + (16 if signed else 0)
    at = 32 + commands
    end = at + len(table) + len(names)
    data = struct.pack("<8I", 0xFEEDFACF, cpu, 0, 2, 3 if signed else 2, commands, 0, 0)
    data += struct.pack("<6I", 0xC, 72, 24, 0, 0, 0) + name
    data += struct.pack("<6I", 0x2, 24, at, 2 + len(symbols), at + len(table), len(names))
    if signed:
        data += struct.pack("<4I", 0x1D, 16, end, 20 + 44 + 32)
    data += table + names
    if signed:
        data += struct.pack(">5I", 0xFADE0CC0, 20 + 44 + 32, 1, 0, 20)
        data += struct.pack(">9I4BI", 0xFADE0C02, 44 + 32, 0x20400, flags, 44, 0, 0, 1, end, 32, 2, 0, 12, 0)
        data += hashlib.sha256(data[:end]).digest()
    return data


def pe(machine=0x8664, imports=("KERNEL32.dll",), delayed=(), symbols=0, section=b".text"):
    data = bytearray(0x800)
    data[:2] = b"MZ"
    struct.pack_into("<I", data, 0x3C, 0x80)
    data[0x80:0x84] = b"PE\0\0"
    struct.pack_into("<HHIIIHH", data, 0x84, machine, 1, 0, symbols and 0x700, symbols, 240, 0)
    struct.pack_into("<H", data, 0x98, 0x20B)
    struct.pack_into("<I", data, 0x98 + 108, 16)
    struct.pack_into("<8s4I", data, 0x98 + 240, section, 0x600, 0x1000, 0x600, 0x200)
    names = 0x400
    for index, size, field, libraries in ((1, 20, 12, imports), (13, 32, 4, delayed)):
        table = 0x200 + index * 16
        if libraries:
            struct.pack_into("<I", data, 0x98 + 112 + index * 8, table + 0xE00)
        for i, library in enumerate(libraries):
            struct.pack_into("<I", data, table + i * size + field, names + 0xE00)
            data[names:names + len(library)] = library.encode()
            names += len(library) + 1
    return bytes(data)


GOOD = {"linux-x64": elf(), "linux-arm64": elf(183), "macos-arm64": macho(), "windows-x64": pe(),
        "windows-arm64": pe(0xAA64)}


def without_body(notices, title):
    """The notices with the heading of a component, but without its text."""
    start = notices.index(b"\n", notices.index(b"\n" + title) + 1)
    return notices[:start] + notices[notices.index(b"\n====", start):]


class Formats(unittest.TestCase):
    def test_accepts_what_we_ship(self):
        for platform, data in GOOD.items():
            self.assertEqual(binary_format.check(platform, data), [], platform)
        self.assertEqual(binary_format.check("macos-arm64", macho(symbols=[("_rust_eh_personality", 0x0F)])), [])
        # A static-pie file keeps its dynamic symbols.
        self.assertEqual(binary_format.check("linux-x64", elf(sections=[(".dynsym", 11)])), [])

    def test_rejects(self):
        for platform, data, why in [
            ("linux-x64", elf(183), "another CPU"),
            ("linux-arm64", GOOD["macos-arm64"], "cannot be read as ELF"),
            # Symbols without debug information, and the other way round.
            ("linux-x64", elf(sections=[(".symtab", 2)]), "symbol table: .symtab"),
            ("linux-x64", elf(sections=[(".debug_info", 1)]), "debug information: .debug_info"),
            ("linux-x64", elf(needed=True), "loads libc.so.6"),
            ("linux-x64", elf(interpreter=True), "dynamic loader /ld"),
            ("linux-x64", elf()[:0x300], "cannot be read as ELF"),
            ("macos-arm64", macho(cpu=0x01000007), "another CPU"),
            ("macos-arm64", macho(symbols=[("_main", 0x0F)]), "symbol table with _main"),
            ("macos-arm64", macho(symbols=[("local", 0x0E)]), "symbol table with local"),
            ("macos-arm64", macho(symbols=[("main.rs", 0x64)]), "symbol table with main.rs"),
            ("macos-arm64", macho(library="/opt/homebrew/lib/libz.dylib"), "loads /opt/homebrew/lib/libz.dylib"),
            ("macos-arm64", macho(library="@rpath/libunwind.dylib"), "loads @rpath/libunwind.dylib"),
            ("macos-arm64", macho(signed=False), "no code signature"),
            ("macos-arm64", macho(flags=0), "not ad hoc"),
            ("macos-arm64", macho().replace(b"_malloc", b"_calloc"), "signature does not match"),
            ("windows-x64", GOOD["windows-arm64"], "another CPU"),
            ("windows-x64", pe(imports=["KERNEL32.dll", "VCRUNTIME140.dll"]), "loads vcruntime140.dll"),
            ("windows-x64", pe(delayed=["other.dll"]), "loads other.dll"),
            ("windows-x64", pe(imports=[]), "loads no system library"),
            ("windows-x64", pe(symbols=3), "COFF symbol table"),
            ("windows-x64", pe(section=b"/4"), "debug section"),
        ]:
            self.assertIn(why, "; ".join(binary_format.check(platform, data)), platform)


class Release(unittest.TestCase):
    """Packs a made-up release as the workflow does, then damages it."""

    @classmethod
    def setUpClass(cls):
        cls.tmp = tempfile.mkdtemp(prefix="redvig-release-checks.")
        cls.addClassCleanup(shutil.rmtree, cls.tmp)
        jar = io.BytesIO()
        with zipfile.ZipFile(jar, "w") as z:
            for name in check_archives.LEGAL:
                z.writestr(f"META-INF/{name}", check_archives.read(name))
        with zipfile.ZipFile(f"{cls.tmp}/module.zip", "w") as z:
            for name in check_archives.JARS:
                info = zipfile.ZipInfo(name)
                info.external_attr = 0o100555 << 16
                z.writestr(info, jar.getvalue())
        cls.pack("good")
        subprocess.run([sys.executable, f"{HERE}/make_record.py", VERSION, f"{cls.tmp}/good", f"{cls.tmp}/record"], check=True)

    @classmethod
    def pack(cls, name, **binaries):
        args = []
        for platform, data in {**GOOD, **{k.replace("_", "-"): v for k, v in binaries.items()}}.items():
            with open(f"{cls.tmp}/{name}-{platform}", "wb") as f:
                f.write(data)
            args += ["--binary", f"{platform}={cls.tmp}/{name}-{platform}"]
        subprocess.run([PACKAGER, "--version", VERSION, "--out-dir", f"{cls.tmp}/{name}", "--intellij",
                        f"{cls.tmp}/module.zip", "--licenses-dir", os.path.dirname(LICENSE_FILE), *args],
                       check=True, stdout=subprocess.DEVNULL)

    def check(self, name):
        done = subprocess.run([sys.executable, f"{HERE}/check_archives.py", VERSION, f"{self.tmp}/{name}"],
                              capture_output=True, text=True)
        return done.returncode, done.stderr

    def copy(self, name):
        shutil.copytree(f"{self.tmp}/good", f"{self.tmp}/{name}")
        return f"{self.tmp}/{name}"

    def test_a_good_release(self):
        self.assertEqual(self.check("good"), (0, ""))

    def test_swapped_architectures(self):
        self.pack("swapped", linux_x64=GOOD["linux-arm64"], linux_arm64=GOOD["linux-x64"])
        code, errors = self.check("swapped")
        self.assertEqual((code, errors.count("another CPU")), (1, 2), errors)

    def test_missing_files(self):
        path = f"{self.copy('no-runtime')}/redvig-intellij-{VERSION}.zip"
        with zipfile.ZipFile(path) as z:
            kept = [(i, z.read(i)) for i in z.infolist() if i.filename != "redvig-runtime.jar"]
        with zipfile.ZipFile(path, "w") as z:
            for info, data in kept:
                z.writestr(info, data)
        os.remove(f"{self.tmp}/no-runtime/redvig-{VERSION}-linux-x64.tar.gz")
        code, errors = self.check("no-runtime")
        self.assertEqual(code, 1)
        self.assertIn(f"redvig-intellij-{VERSION}.zip: holds", errors)
        self.assertIn(f"redvig-{VERSION}-linux-x64.tar.gz: cannot be read", errors)

    def test_modes_and_notices(self):
        archive = f"redvig-{VERSION}-linux-x64.tar.gz"
        files = {"redvig": GOOD["linux-x64"], **{name: check_archives.read(name) for name in check_archives.LEGAL}}
        with open(f"{self.tmp}/good/THIRD-PARTY-NOTICES.txt", "rb") as f:
            files["THIRD-PARTY-NOTICES.txt"] = f.read()
        for name, mode, changes, why in [
            ("mode", 0o644, {}, "redvig has the mode 644"),
            ("empty", 0o755, {"THIRD-PARTY-NOTICES.txt": b""}, "THIRD-PARTY-NOTICES.txt is empty"),
            ("component", 0o755, {"THIRD-PARTY-NOTICES.txt": files["THIRD-PARTY-NOTICES.txt"].replace(b"\nmusl ", b"\n")},
             "no entry for musl 1.2.3"),
            # The text of the license is still there, below another component.
            ("section", 0o755, {"THIRD-PARTY-NOTICES.txt": without_body(files["THIRD-PARTY-NOTICES.txt"], b"grep-matcher ")},
             "THIRD-PARTY-NOTICES.txt is not the one that this source makes"),
            ("license", 0o755, {"LICENSE": b"MIT"}, "LICENSE is not the one of redvig"),
            ("notice", 0o755, {"NOTICE": None}, "holds redvig, LICENSE, THIRD-PARTY-NOTICES.txt; expected"),
        ]:
            work = self.copy(name)
            with tarfile.open(f"{work}/{archive}", "w:gz") as t:
                for file, data in {**files, **changes}.items():
                    if data is not None:
                        info = tarfile.TarInfo(file)
                        info.size, info.mode = len(data), mode if file == "redvig" else 0o644
                        t.addfile(info, io.BytesIO(data))
            code, errors = self.check(name)
            self.assertEqual((code, errors.count("FAIL")), (1, 1), errors)
            self.assertIn(why, errors)

    def test_a_jar_without_our_license(self):
        self.assertEqual(check_archives.check_jar(b"plugin"), ["is not a JAR"])
        jar = io.BytesIO()
        with zipfile.ZipFile(jar, "w") as z:
            z.writestr("META-INF/LICENSE", check_archives.read("LICENSE"))
        self.assertEqual(check_archives.check_jar(jar.getvalue()), ["has no META-INF/NOTICE of redvig"])

    def test_our_notice_has_the_notices_of_adapted_code(self):
        ours = check_archives.read("NOTICE").decode()
        found = 0
        for path in glob.glob(f"{check_archives.ROOT}/licenses/*.cdx.json"):
            with open(path, encoding="utf-8") as f:
                component = json.load(f)["metadata"]["component"]
            values = [(p["name"], p["value"]) for p in component["properties"]]
            if ("redvig:usage", "derived-source") in values:
                found += 1
                self.assertIn(component["version"], ours)
                for name, value in values:
                    self.assertTrue(name != "redvig:notice" or value in ours, path)
        self.assertGreater(found, 0)

    def test_published_assets(self):
        tmp = self.tmp
        with open(f"{tmp}/openssl.log", "w") as log:
            subprocess.run(["openssl", "req", "-x509", "-newkey", "rsa:2048", "-keyout", f"{tmp}/key", "-out", f"{tmp}/crt",
                            "-days", "1", "-nodes", "-subj", "/CN=localhost", "-addext", "subjectAltName=DNS:localhost"],
                           check=True, stderr=log)
        requests = []

        class Handler(http.server.SimpleHTTPRequestHandler):
            def log_message(self, *args):
                requests.append(self.path)

        context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        context.load_cert_chain(f"{tmp}/crt", f"{tmp}/key")
        server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), lambda *a: Handler(*a, directory=tmp))
        server.socket = context.wrap_socket(server.socket, server_side=True)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)

        def verify(name):
            with open(f"{tmp}/record/modules.json") as f:
                record = re.sub(r"https://github.com/[^\"]*/", f"https://localhost:{server.server_port}/{name}/", f.read())
            with open(f"{tmp}/{name}.json", "w") as f:
                f.write(record)
            requests.clear()
            done = subprocess.run([sys.executable, f"{HERE}/verify_assets.py", f"{tmp}/{name}.json", "--attempts", "1"],
                                  capture_output=True, text=True, env={**os.environ, "SSL_CERT_FILE": f"{tmp}/crt"})
            self.assertEqual(done.stderr, "")
            return done.returncode, [line for line in done.stdout.splitlines() if not line.startswith("OK: ")]

        self.assertEqual(verify("good"), (0, []))
        # Each archive once, both of the IDE module included.
        self.assertEqual(len(requests), 7)

        asset = f"redvig-{VERSION}-windows-x64.zip"
        with open(f"{tmp}/good/{asset}", "rb") as f:
            good = f.read()
        for name, data, why in [("missing", None, "404"), ("truncated", good[:-1], f"has {len(good) - 1} bytes"),
                                ("longer", good + b"x", "has more than"),
                                ("changed", good[:50] + bytes([good[50] ^ 1]) + good[51:], "has the SHA-256")]:
            work = self.copy(name)
            os.remove(f"{work}/{asset}")
            if data:
                with open(f"{work}/{asset}", "wb") as f:
                    f.write(data)
            code, failures = verify(name)
            self.assertEqual((code, len(failures)), (1, 1), failures)
            self.assertIn(why, failures[0])
            self.assertIn(asset, failures[0])


class Site(unittest.TestCase):
    def test_waits_for_the_signed_scripts(self):
        tmp = tempfile.mkdtemp(prefix="redvig-site.")
        self.addCleanup(shutil.rmtree, tmp)
        for directory, text in (("signed", "new"), ("site", "old")):
            os.mkdir(f"{tmp}/{directory}")
            for name in ("install.sh", "install.sh.sig", "install.ps1", "install.ps1.sig"):
                with open(f"{tmp}/{directory}/{name}", "w") as f:
                    f.write(text)

        class Handler(http.server.SimpleHTTPRequestHandler):
            def log_message(self, *args):
                pass

            def do_GET(self):
                # Cloudflare, in front of redvig.dev, refuses Python by its default name.
                if self.headers["User-Agent"].startswith("Python-urllib"):
                    return self.send_error(403)
                super().do_GET()

        server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), lambda *a: Handler(*a, directory=f"{tmp}/site"))
        threading.Thread(target=server.serve_forever, daemon=True).start()
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)

        def wait(seconds):
            return subprocess.Popen([sys.executable, f"{HERE}/wait_site.py", f"{tmp}/signed", "--seconds", str(seconds),
                                     "--site", f"http://127.0.0.1:{server.server_port}"],
                                    stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)

        def deploy(*names):
            for name in names:
                shutil.copy(f"{tmp}/signed/{name}", f"{tmp}/site/{name}")

        old = wait(0)
        self.assertEqual((old.communicate()[1].count("has other bytes"), old.returncode), (4, 1))
        deploy("install.sh", "install.sh.sig", "install.ps1")
        os.remove(f"{tmp}/site/install.ps1.sig")
        partly = wait(0)
        errors = partly.communicate()[1]
        self.assertEqual((errors.count("FAIL"), "install.ps1.sig cannot be read" in errors, partly.returncode), (1, True, 1))
        late = wait(60)
        with self.assertRaises(subprocess.TimeoutExpired):
            late.wait(1)
        deploy("install.ps1.sig")
        self.assertEqual((late.communicate()[1], late.returncode), ("", 0))


class Workflow(unittest.TestCase):
    """The order of release.yml: a human approves only a verified release, with a key that sees no archive."""

    @classmethod
    def setUpClass(cls):
        with open(WORKFLOW) as f:
            jobs = f.read().split("\njobs:\n")[1]
        # Without comments: they may name what a job must not have.
        jobs = "\n".join(line for line in jobs.splitlines() if not line.lstrip().startswith("#"))
        parts = re.split(r"^  ([a-z-]+):\n", jobs, flags=re.M)
        cls.jobs = dict(zip(parts[1::2], parts[2::2]))

    def needs(self, job):
        found = re.search(r"^    needs: (.*)$", self.jobs[job], re.M)
        direct = re.findall(r"[a-z-]+", found[1]) if found else []
        return set(direct).union(*(self.needs(j) for j in direct))

    def test_order(self):
        self.assertLessEqual({"build", "pack", "try", "publish", "verify"}, self.needs("sign"))
        self.assertLessEqual({"pack", "try"}, self.needs("publish"))
        self.assertIn("land", self.needs("promote"))
        latest = [job for job, body in self.jobs.items() if "--latest" in body]
        self.assertEqual(latest, ["promote"])
        self.assertLess(self.jobs["promote"].index("wait_site.py"), self.jobs["promote"].index("--latest"))
        for job in self.jobs:
            self.assertNotIn("try-macos", self.needs(job), "a Mac can take hours to start: nothing waits for it")
            self.assertNotRegex(self.jobs[job], r"\n    if: .*(always|failure|cancelled)\(|continue-on-error")

    def test_keys(self):
        with_secrets = {job for job, body in self.jobs.items() if "secrets." in body or "\n    environment:" in body}
        self.assertEqual(with_secrets, {"build", "sign"})
        self.assertIn("\n    environment: release\n", self.jobs["sign"])
        can_write = {job for job, body in self.jobs.items() if ": write" in body}
        self.assertEqual(can_write, {"publish", "land", "promote"})

    def test_a_failed_check_is_not_hidden_by_a_pipe(self):
        # Without `shell: bash`, a step does not notice that the command before `| tee` failed.
        for script in ("try_core.py", "verify_assets.py"):
            step, = [s for body in self.jobs.values() for s in body.split("\n      - ") if script in s]
            self.assertIn("shell: bash\n", step)

    def test_sign_gets_only_the_scripts(self):
        downloads = re.findall(r"download-artifact@\S+\n((?:        .*\n)*)", self.jobs["sign"])
        self.assertEqual(len(downloads), 1)
        self.assertIn("name: scripts\n", downloads[0])
        self.assertEqual(re.findall(r"run: (.*)", self.jobs["sign"]), ["python3 tools/release/sign.py scripts"])


if __name__ == "__main__":
    unittest.main(argv=sys.argv[:1])
