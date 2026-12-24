"""Turns a signed release into the publication commit's changes, in the working tree.

Usage: python3 tools/release/publish.py RECORD_DIR SIGNED_DIR

RECORD_DIR has the release record (version.txt, modules.json); SIGNED_DIR has the rendered install scripts and
their signatures. It renders the scripts again from this checkout, which must give the same bytes, and verifies the
signatures with the released core. tools/release/check.sh then checks the archives of the whole release.
See specs/distribution/release-process.md.
"""

import hashlib
import io
import json
import os
import platform
import shutil
import subprocess
import sys
import tarfile
import tempfile
import urllib.request

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
RELEASE = f"{ROOT}/dist/install/release"
SCRIPTS = ["install.sh", "install.ps1"]


def read(path):
    with open(path, "rb") as f:
        return f.read()


def main():
    record, signed = (os.path.abspath(a) for a in sys.argv[1:])
    table = json.loads(read(f"{record}/modules.json"))
    os.makedirs(RELEASE, exist_ok=True)
    shutil.copyfile(f"{record}/version.txt", f"{RELEASE}/version.txt")
    shutil.copyfile(f"{record}/modules.json", f"{ROOT}/dist/install/modules.json")
    subprocess.run(["./bazelw", "build", "//dist/install:install_scripts"], check=True, cwd=ROOT)
    for name in SCRIPTS:
        if read(f"{ROOT}/bazel-bin/dist/install/{name}") != read(f"{signed}/{name}"):
            sys.exit(f"{name} renders differently here: this checkout is not the one that was released")
        shutil.copyfile(f"{signed}/{name}", f"{ROOT}/dist/install/testdata/golden/{name}")
        shutil.copyfile(f"{signed}/{name}.sig", f"{RELEASE}/{name}.sig")

    host = {"Darwin": "macos", "Linux": "linux"}[platform.system()] + \
        {"arm64": "-arm64", "aarch64": "-arm64", "x86_64": "-x64"}[platform.machine()]
    core = next(row for row in table["platforms"][host] if row["id"] == "redvig")
    data = urllib.request.urlopen(core["url"], timeout=120).read()
    if (len(data), hashlib.sha256(data).hexdigest()) != (core["size"], core["sha256"]):
        sys.exit(f"the published asset differs from the build output: {core['url']}")
    with tempfile.TemporaryDirectory() as tmp:
        with tarfile.open(fileobj=io.BytesIO(data)) as tar:
            tar.extractall(tmp, filter="data")
        ids = [name + " " + subprocess.run([f"{tmp}/redvig", "verify-script", f"{signed}/{name}"], check=True,
                                           capture_output=True, text=True).stdout.strip() for name in SCRIPTS]
    with open(f"{RELEASE}/script-ids.txt", "w") as f:
        f.write("\n".join(ids) + "\n")
    print("\n".join(["signed and verified:", *ids]))


main()
