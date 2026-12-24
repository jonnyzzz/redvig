"""Signs install.sh and install.ps1 with the release key.

Usage: python3 tools/release/sign.py DIR [--key FILE]     writes DIR/install.sh.sig and DIR/install.ps1.sig

Without --key, the key is the environment variable REDVIG_RELEASE_KEY: the secret of the `release` environment.
See specs/distribution/release-process.md.
"""

import argparse
import io
import os
import subprocess
import sys
import tarfile

SCRIPTS = ["install.sh", "install.ps1"]
# OpenSSH 10.6 or later makes ssh-mldsa44-ed25519 signatures. Machines still have older versions, so signing
# runs in a container without network; the key goes in through stdin and stays in the container's memory.
IMAGE = "alpine:edge@sha256:2dea97a48e36f00d50cb2bb9dda99384da355affd1e2041e85dcf20321d9cc83"


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("dir")
    parser.add_argument("--key")
    args = parser.parse_args()
    key = open(os.path.expanduser(args.key), "rb").read() if args.key else os.environ.pop("REDVIG_RELEASE_KEY", "").encode()
    if not key.strip():
        sys.exit("no key: pass --key, or set REDVIG_RELEASE_KEY")

    subprocess.run(["docker", "build", "-q", "-t", "redvig-release-sign", "-"], check=True, stdout=subprocess.DEVNULL,
                   input=f"FROM {IMAGE}\nRUN apk add --no-cache openssh-keygen\n".encode())
    box = io.BytesIO()
    with tarfile.open(fileobj=box, mode="w") as tar:
        for name, data in [("key", key.strip() + b"\n"), *((s, open(f"{args.dir}/{s}", "rb").read()) for s in SCRIPTS)]:
            info = tarfile.TarInfo(name)
            info.size, info.mode = len(data), 0o600
            tar.addfile(info, io.BytesIO(data))
    signed = subprocess.run(
        ["docker", "run", "--rm", "-i", "--network", "none", "--read-only", "--tmpfs", "/w", "-w", "/w",
         "redvig-release-sign", "sh", "-c",
         f"tar -xf - && ssh-keygen -q -Y sign -n redvig-release -f key {' '.join(SCRIPTS)} >&2 && "
         f"tar -cf - {' '.join(s + '.sig' for s in SCRIPTS)}"],
        input=box.getvalue(), stdout=subprocess.PIPE, check=True)
    with tarfile.open(fileobj=io.BytesIO(signed.stdout)) as tar:
        for name in SCRIPTS:
            with open(f"{args.dir}/{name}.sig", "wb") as f:
                f.write(tar.extractfile(name + ".sig").read())


main()
