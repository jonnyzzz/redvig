"""Checks the packed archives of a release before they are published (specs/distribution/release-process.md).

Usage: python3 tools/release/check_archives.py VERSION ARCHIVES_DIR

It reads the archives and runs nothing from them, so one machine checks all platforms.
"""

import functools
import glob
import io
import json
import os
import stat
import subprocess
import sys
import tarfile
import tempfile
import zipfile

import binary_format

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
NOTICES = "THIRD-PARTY-NOTICES.txt"
LEGAL = ["LICENSE", "NOTICE"]
JARS = ["redvig/lib/redvig.jar", "redvig-runtime.jar"]


def read(name):
    with open(os.path.join(ROOT, name), "rb") as f:
        return f.read()


def missing_notices(notices):
    """The shipped components (specs/distribution/licenses.md) whose texts are not in the notices."""
    for path in sorted(glob.glob(f"{ROOT}/licenses/*.cdx.json")):
        with open(path, encoding="utf-8") as f:
            component = json.load(f)["metadata"]["component"]
        values = {(p["name"], p["value"]) for p in component["properties"]}
        if not values & {("redvig:usage", usage) for usage in ("bundled", "downloaded", "derived-source")}:
            continue
        texts = [entry["license"]["text"]["content"] for entry in component["licenses"]]
        texts += [value for name, value in values if name == "redvig:notice"]
        title = f"{component['name']} {component['version']}"
        if f"\n{title}\n" not in notices or any(text.rstrip("\n") not in notices for text in texts):
            yield title


@functools.cache
def expected_notices():
    with tempfile.TemporaryDirectory(prefix="redvig-notices.") as tmp:
        subprocess.run([sys.executable, f"{ROOT}/tools/licenses/notices.py", f"{ROOT}/licenses", f"{tmp}/{NOTICES}"],
                       check=True, stdout=subprocess.DEVNULL)
        return read(f"{tmp}/{NOTICES}")


def check_jar(data):
    try:
        with zipfile.ZipFile(io.BytesIO(data)) as jar:
            entries = {name: jar.read(name) for name in jar.namelist() if name.startswith("META-INF/")}
    except zipfile.BadZipFile:
        return ["is not a JAR"]
    # `redvig ide install` copies a JAR without the files around it.
    return [f"has no META-INF/{name} of redvig" for name in LEGAL if entries.get(f"META-INF/{name}") != read(name)]


def entries(path):
    """The files of an archive: (name, mode, bytes). Anything but a regular file has no bytes."""
    if path.endswith(".zip"):
        with zipfile.ZipFile(path) as z:
            for info in z.infolist():
                mode = info.external_attr >> 16
                yield info.filename, stat.S_IMODE(mode), z.read(info) if stat.S_ISREG(mode) else None
    else:
        with tarfile.open(path, "r:gz") as t:
            for info in t:
                yield info.name, info.mode, t.extractfile(info).read() if info.isreg() else None


def check(path, platform):
    """The problems of one archive: a core's, or the IDE module's when platform is None."""
    core = "redvig.exe" if platform and platform.startswith("windows") else "redvig"
    expected = [*([core] if platform else JARS), *LEGAL, NOTICES]
    try:
        found = list(entries(path))
    except (OSError, EOFError, tarfile.TarError, zipfile.BadZipFile) as e:
        return [f"cannot be read: {e}"]
    names = [name for name, _, _ in found]
    if sorted(names) != sorted(expected):
        return [f"holds {', '.join(names)}; expected {', '.join(expected)}"]
    problems = []
    for name, mode, data in found:
        if not data:
            problems.append(f"{name} is empty, or not a regular file")
            continue
        if name == core and mode != 0o755:
            problems.append(f"{name} has the mode {mode:o}, not 755")
        # Everyone can read it, and only the owner can change it.
        if mode & 0o444 != 0o444 or mode & 0o7022:
            problems.append(f"{name} has the mode {mode:o}")
        if name == core:
            problems += [f"{name} {problem}" for problem in binary_format.check(platform, data)]
        elif name in JARS:
            problems += [f"{name} {problem}" for problem in check_jar(data)]
        elif name in LEGAL and data != read(name):
            problems.append(f"{name} is not the one of redvig")
        elif name == NOTICES:
            missing = [f"{name} has no entry for {title}" for title in missing_notices(data.decode())]
            # A text can be there for another component only, so the whole file counts too.
            if not missing and data != expected_notices():
                missing = [f"{name} is not the one that this source makes"]
            problems += missing
    return problems


def main(version, directory):
    expected = {f"redvig-{version}-{p}.{'zip' if p.startswith('windows') else 'tar.gz'}": p
                for p in binary_format.PLATFORMS}
    expected.update({f"redvig-intellij-{version}.{ext}": None for ext in ("tar.gz", "zip")})
    failed = False
    for name in sorted({n for n in os.listdir(directory) if n.startswith("redvig-")} - set(expected)):
        print(f"FAIL: {name} is not an archive of this release", file=sys.stderr)
        failed = True
    for name, platform in expected.items():
        problems = check(os.path.join(directory, name), platform)
        for problem in problems:
            print(f"FAIL: {name}: {problem}", file=sys.stderr)
        if not problems:
            print(f"OK: {name}")
        failed = failed or bool(problems)
    return int(failed)


if __name__ == "__main__":
    sys.exit(main(*sys.argv[1:]))
