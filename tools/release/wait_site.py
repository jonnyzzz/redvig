"""Waits until redvig.dev serves the signed install scripts of a release, byte for byte.

Usage: python3 tools/release/wait_site.py SIGNED_DIR [--site URL] [--seconds N]

Only then does the release become the latest one (specs/distribution/release-process.md).
"""

import argparse
import http.client
import os
import sys
import time
import urllib.request

FILES = ("install.sh", "install.sh.sig", "install.ps1", "install.ps1.sig")


def differs(site, name, expected):
    # A new address each time, so that no cache answers.
    # Cloudflare refuses Python's default User-Agent.
    url = urllib.request.Request(f"{site}/{name}?check={time.time_ns()}", headers={"User-Agent": "redvig-release"})
    try:
        with urllib.request.urlopen(url, timeout=30) as response:
            return None if response.read(len(expected) + 1) == expected else "has other bytes"
    except (OSError, http.client.HTTPException) as e:
        return f"cannot be read: {e}"


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("signed")
    parser.add_argument("--site", default="https://redvig.dev")
    parser.add_argument("--seconds", type=float, default=1200)
    args = parser.parse_args()
    expected = {}
    for name in FILES:
        with open(os.path.join(args.signed, name), "rb") as f:
            expected[name] = f.read()
    end = time.monotonic() + args.seconds
    while True:
        wrong = {name: why for name, data in expected.items() if (why := differs(args.site, name, data))}
        if not wrong:
            print(f"OK: {args.site} serves the signed scripts")
            return
        if time.monotonic() >= end:
            sys.exit("\n".join(f"FAIL: {args.site}/{name} {why}" for name, why in wrong.items()))
        print(f"waiting: {wrong}", flush=True)
        time.sleep(min(10, args.seconds))


main()
