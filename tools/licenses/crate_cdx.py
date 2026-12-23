"""Writes licenses/<crate>.cdx.json for every crate of cli/Cargo.lock that has none for its version.

Usage: python3 tools/licenses/crate_cdx.py CARGO     (a cargo binary; crates must be in its registry cache)

The license texts come from the crate archives. The result is a draft: read the new files and the
table rows it prints before committing them (specs/distribution/licenses.md).
"""

import glob
import json
import os
import re
import subprocess
import sys

root = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
meta = json.loads(subprocess.run(
    [sys.argv[1], "metadata", "--format-version", "1", "--locked", "--manifest-path", f"{root}/cli/Cargo.toml"],
    check=True, capture_output=True, text=True).stdout)
packages = {p["id"]: p for p in meta["packages"]}
nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}

# Bundled: reachable from the redvig binary over normal dependencies, except proc macros.
core = next(p["id"] for p in meta["packages"] if p["name"] == "redvig")
bundled, queue = set(), [core]
while queue:
    ident = queue.pop()
    if ident in bundled or any("proc-macro" in t["kind"] for t in packages[ident]["targets"]):
        continue
    bundled.add(ident)
    queue += [d["pkg"] for d in nodes[ident]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]

MARKS = {"MIT": "Permission is hereby granted, free of charge", "Apache-2.0": "Apache License",
         "BSD-3-Clause": "Neither the name", "Unlicense": "released into the public domain", "ISC": "Permission to use, copy",
         "BSL-1.0": "Boost Software License", "Unicode-3.0": "UNICODE LICENSE", "BSD-1-Clause": "Redistributions of source",
         "Zlib": "provided 'as-is'", "BSD-2-Clause": "Redistributions of source"}
failed = False
for ident, p in sorted(packages.items(), key=lambda i: i[1]["name"]):
    if p["source"] is None:
        continue
    known = [json.load(open(f))["metadata"]["component"] for f in glob.glob(f"{root}/licenses/{p['name']}*.cdx.json")]
    if any(c["name"] == p["name"] and c["version"] == p["version"] for c in known):
        continue
    crate = os.path.dirname(p["manifest_path"])
    texts = {}
    for f in sorted(glob.glob(f"{crate}/*")):
        if re.match(r"(?i)(licen[sc]e|copying|unlicense)", os.path.basename(f)) and os.path.isfile(f):
            texts[f] = open(f, encoding="utf-8").read()
    expression = p["license"].replace("/", " OR ")
    licenses = []
    for spdx in dict.fromkeys(re.findall(r"[A-Za-z0-9.-]+", expression)):
        if spdx in ("OR", "AND", "WITH"):
            continue
        text = next((t for t in texts.values() if MARKS.get(spdx, "\0") in t), None)
        if text is None:
            print(f"MISSING TEXT: {p['name']} {p['version']}: {spdx}", file=sys.stderr)
            failed = True
            continue
        licenses.append({"license": {"id": spdx, "text": {"contentType": "text/plain", "content": text}}})
    lines = [l.strip() for t in texts.values() for l in t.splitlines()
             if re.match(r"\s*Copyright (\(c\)|©|\d)", l, re.I) and "[yyyy]" not in l]
    authors = [re.sub(r"\s*<.*?>", "", a) for a in p["authors"]] or [f"The {p['name']} developers"]
    url = p["repository"] or f"https://crates.io/crates/{p['name']}"
    usage = "bundled" if ident in bundled else "build-tool"
    old = any(c["name"] == p["name"] for c in known)
    name = f"{p['name']}-{p['version'].split('.')[0]}" if old else p["name"]
    component = {
        "type": "file", "bom-ref": name, "supplier": {"name": authors[0], "url": [url]},
        "authors": [{"name": a} for a in authors], "name": p["name"], "version": p["version"],
        "description": " ".join((p["description"] or p["name"]).split()), "licenses": licenses,
        "copyright": "\n".join(dict.fromkeys(lines)) or f"Copyright (c) {', '.join(authors)}",
        "purl": f"pkg:cargo/{p['name']}@{p['version']}",
        "externalReferences": [{"type": "website", "url": url}, {"type": "vcs", "url": url}],
        "properties": [{"name": "redvig:license-expression", "value": expression},
                       {"name": "redvig:usage", "value": usage}],
    }
    notice = next((f for f in glob.glob(f"{crate}/NOTICE*")), None)
    if notice:
        component["properties"].append({"name": "redvig:notice", "value": open(notice, encoding="utf-8").read()})
    with open(f"{root}/licenses/{name}.cdx.json", "w") as f:
        json.dump({"bomFormat": "CycloneDX", "specVersion": "1.6", "version": 1,
                   "metadata": {"component": component}}, f, indent=2, ensure_ascii=False)
        f.write("\n")
    short = component["description"].split(". ")[0].rstrip(".")
    print(f"| [{name}.cdx.json]({name}.cdx.json) | {p['name']} {p['version']} ({short}) | {expression} | `{usage}` |")
sys.exit(failed)
