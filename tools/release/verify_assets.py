"""Downloads the published archives of a release and compares them with the record made before the upload.

Usage: python3 tools/release/verify_assets.py MODULES_JSON [--attempts N]

It runs before a human is asked to approve the signing (specs/distribution/release-process.md). It checks
every archive, reports all that differ, and runs nothing from them.
"""

import argparse
import hashlib
import http.client
import json
import sys
import time
import urllib.request


def problem(url, size, sha256, attempts):
    if not url.startswith("https://"):
        return "is not an https:// URL"
    for attempt in range(1, attempts + 1):
        try:
            with urllib.request.urlopen(url, timeout=120) as response:
                data = response.read(size + 1)
            break
        except (OSError, http.client.HTTPException) as e:
            if attempt == attempts:
                return f"cannot be downloaded: {e}"
            time.sleep(5 * attempt)
    if len(data) != size:
        return f"has {'more than ' if len(data) > size else ''}{min(len(data), size)} bytes, the record says {size}"
    if hashlib.sha256(data).hexdigest() != sha256:
        return f"has the SHA-256 {hashlib.sha256(data).hexdigest()}, the record says {sha256}"
    return None


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("modules")
    parser.add_argument("--attempts", type=int, default=5)
    args = parser.parse_args()
    with open(args.modules) as f:
        platforms = json.load(f)["platforms"]
    # The IDE module has a row for each platform and two archives.
    assets = sorted({(r["url"], r["size"], r["sha256"]) for rows in platforms.values() for r in rows})
    if not assets:
        sys.exit("FAIL: the record has no archives")
    failed = False
    for url, size, sha256 in assets:
        why = problem(url, size, sha256, args.attempts)
        print(f"FAIL: {url} {why}" if why else f"OK: {url.rsplit('/', 1)[1]} {size} bytes, SHA-256 {sha256}")
        failed = failed or bool(why)
    sys.exit(int(failed))


main()
