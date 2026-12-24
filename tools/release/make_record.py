"""Writes the release record from the packed archives: modules.json and version.txt.

Usage: make_record.py VERSION ARCHIVES_DIR OUT_DIR
Runs in the release workflow before the upload, so the hashes are those of the build outputs.
"""

import hashlib
import json
import os
import sys

version, archives, out = sys.argv[1:]


def row(module, name, ext, path):
    with open(os.path.join(archives, name), "rb") as f:
        data = f.read()
    return {
        "id": module,
        "version": version,
        "url": f"https://github.com/jonnyzzz/redvig/releases/download/v{version}/{name}",
        "sha256": hashlib.sha256(data).hexdigest(),
        "size": len(data),
        "format": ext,
        "path": path,
    }


platforms = {}
for key in ["linux-x64", "linux-arm64", "macos-arm64", "windows-x64", "windows-arm64"]:
    windows = key.startswith("windows")
    ext = "zip" if windows else "tar.gz"
    platforms[key] = [
        row("redvig", f"redvig-{version}-{key}.{ext}", ext, "redvig.exe" if windows else "redvig"),
        # The same on every platform, in the format that its install script unpacks.
        row("intellij", f"redvig-intellij-{version}.{ext}", ext, "redvig/lib/redvig.jar"),
    ]
os.makedirs(out, exist_ok=True)
with open(os.path.join(out, "modules.json"), "w") as f:
    json.dump({"platforms": platforms}, f, indent=2)
    f.write("\n")
with open(os.path.join(out, "version.txt"), "w") as f:
    f.write(version + "\n")
