"""The operator's half of a release: turns a finished release workflow run into a signed publication commit.

Usage: python3 tools/release/publish.py RUN_ID [--key ~/.redvig-release/primary]

It downloads the release record of the run, checks every published asset against it, renders the install
scripts, signs them with the release key, verifies the result with the released core, and leaves the changes
in the working tree. Commit them and open a pull request; the site deploys the release after the merge.
See specs/distribution/release-process.md.
"""

import argparse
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
# OpenSSH 10.6 or later makes ssh-mldsa44-ed25519 signatures. Machines still have older versions, so signing
# runs in a container without network; the key goes in through stdin and stays in the container's memory.
IMAGE = "alpine:edge@sha256:2dea97a48e36f00d50cb2bb9dda99384da355affd1e2041e85dcf20321d9cc83"


def run(*args, **kw):
    return subprocess.run(args, check=True, cwd=ROOT, **kw)


def sign(key, scripts):
    run("docker", "build", "-q", "-t", "redvig-release-sign", "-", stdout=subprocess.DEVNULL,
        input=f"FROM {IMAGE}\nRUN apk add --no-cache openssh-keygen\n".encode())
    box = io.BytesIO()
    with tarfile.open(fileobj=box, mode="w") as tar:
        for name, path in [("key", key), *((s, p) for s, p in scripts.items())]:
            data = open(path, "rb").read()
            info = tarfile.TarInfo(name)
            info.size, info.mode = len(data), 0o600
            tar.addfile(info, io.BytesIO(data))
    signed = run("docker", "run", "--rm", "-i", "--network", "none", "--read-only", "--tmpfs", "/w", "-w", "/w",
                 "redvig-release-sign", "sh", "-c",
                 f"tar -xf - && ssh-keygen -q -Y sign -n redvig-release -f key {' '.join(scripts)} >&2 && "
                 f"tar -cf - {' '.join(s + '.sig' for s in scripts)}", input=box.getvalue(), capture_output=True)
    with tarfile.open(fileobj=io.BytesIO(signed.stdout)) as tar:
        return {name: tar.extractfile(name + ".sig").read() for name in scripts}


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("run_id")
    parser.add_argument("--key", default="~/.redvig-release/primary")
    args = parser.parse_args()
    key = os.path.expanduser(args.key)

    info = json.loads(run("gh", "run", "view", args.run_id, "--json", "workflowName,conclusion,headBranch",
                          capture_output=True).stdout)
    if info != {"workflowName": "Release", "conclusion": "success", "headBranch": "main"}:
        sys.exit(f"not a successful Release run on main: {info}")

    with tempfile.TemporaryDirectory() as tmp:
        run("gh", "run", "download", args.run_id, "-n", "release-record", "-D", tmp)
        version = open(f"{tmp}/version.txt").read().strip()
        table = json.load(open(f"{tmp}/modules.json"))
        host = {"Darwin": "macos", "Linux": "linux"}[platform.system()] + \
            {"arm64": "-arm64", "aarch64": "-arm64", "x86_64": "-x64"}[platform.machine()]
        for name, (row,) in table["platforms"].items():
            data = urllib.request.urlopen(row["url"], timeout=120).read()
            if (len(data), hashlib.sha256(data).hexdigest()) != (row["size"], row["sha256"]):
                sys.exit(f"the published asset differs from the build output: {row['url']}")
            print(f"checked {name}: {row['size']} bytes")
            if name == host:
                with tarfile.open(fileobj=io.BytesIO(data)) as tar:
                    tar.extractall(tmp, filter="data")

        os.makedirs(RELEASE, exist_ok=True)
        shutil.copy(f"{tmp}/version.txt", f"{RELEASE}/version.txt")
        shutil.copy(f"{tmp}/modules.json", f"{ROOT}/dist/install/modules.json")
        run("./bazelw", "build", "//dist/install:install_scripts")
        rendered = {s: f"{ROOT}/bazel-bin/dist/install/{s}" for s in SCRIPTS}
        signatures = sign(key, rendered)
        ids = []
        for name, path in rendered.items():
            shutil.copy(path, f"{tmp}/{name}")
            for place in [tmp, RELEASE]:
                with open(f"{place}/{name}.sig", "wb") as f:
                    f.write(signatures[name])
            shutil.copyfile(path, f"{ROOT}/dist/install/testdata/golden/{name}")
            ids.append(name + " " + run(f"{tmp}/redvig", "verify-script", f"{tmp}/{name}", capture_output=True,
                                        text=True).stdout.strip())
        with open(f"{RELEASE}/script-ids.txt", "w") as f:
            f.write("\n".join(ids) + "\n")
        print("\n".join([f"redvig {version} is signed:", *ids]))


main()
