"""Writes THIRD-PARTY-NOTICES.txt from the bundled, downloaded, and derived-source files of a licenses directory.

Usage: python3 tools/licenses/notices.py LICENSES_DIR OUT_FILE     (specs/distribution/licenses.md)
"""

import json
import os
import re
import sys

licenses_dir, out_path = sys.argv[1], sys.argv[2]

USAGE_KEEP = {"bundled", "downloaded", "derived-source"}

def usage_of(component):
    names = []
    for prop in component.get("properties") or []:
        if prop.get("name") == "redvig:usage":
            names.append(prop.get("value"))
    return names

sections = []
for fname in sorted(os.listdir(licenses_dir)):
    if not fname.endswith(".cdx.json"):
        continue
    path = os.path.join(licenses_dir, fname)
    with open(path, encoding="utf-8") as f:
        doc = json.load(f)
    component = (doc.get("metadata") or {}).get("component")
    if not component:
        continue
    usages = usage_of(component)
    if not any(u in USAGE_KEEP for u in usages):
        continue
    name = component.get("name", fname)
    version = component.get("version", "")
    supplier = component.get("supplier") or {}
    copyright = component.get("copyright", "")
    website = ""
    for ref in component.get("externalReferences") or []:
        if ref.get("type") == "website" and ref.get("url"):
            website = ref["url"]
            break
    license_ids = []
    for lic in component.get("licenses") or []:
        license_obj = lic.get("license") or {}
        license_ids.append(license_obj.get("id") or license_obj.get("name") or "?")
    expression = ""
    notice = ""
    for prop in component.get("properties") or []:
        if prop.get("name") == "redvig:license-expression":
            expression = prop.get("value", "")
        elif prop.get("name") == "redvig:notice":
            notice = ""
            notice = prop.get("value", "")

    sections.append({
        "name": name,
        "version": version,
        "supplier": supplier.get("name") or "",
        "copyright": copyright,
        "website": website,
        "license_ids": license_ids,
        "expression": expression,
        "usages": usages,
        "notice": notice,
        "licenses": component.get("licenses") or [],
    })

lines = [
    "THIRD-PARTY-NOTICES",
    "",
    "This file lists the third-party components that ship inside the redvig",
    "release archives, with their license texts. It is generated from the",
    "/licenses directory (specs/distribution/licenses.md); do not edit by hand.",
    "",
]
for section in sections:
    lines.append("=" * 78)
    lines.append(f"{section['name']} {section['version']}".strip())
    if section["website"]:
        lines.append(f"Website: {section['website']}")
    if section["supplier"]:
        lines.append(f"Supplier: {section['supplier']}")
    if section["copyright"]:
        lines.append(f"Copyright: {section['copyright']}")
    lines.append(f"License: {', '.join(section['license_ids'])}")
    if section["expression"]:
        lines.append(f"License expression: {section['expression']}")
    lines.append(f"Usage: {', '.join(section['usages'])}")
    lines.append("")
    lines.append("License text:")
    for lic in section["licenses"]:
        license_obj = lic.get("license") or {}
        text = (license_obj.get("text") or {}).get("content")
        if text:
            lines.append(text.rstrip("\n"))
            lines.append("")
    if section["notice"]:
        lines.append("Notice:")
        lines.append(section["notice"].rstrip("\n"))
        lines.append("")

with open(out_path, "w", encoding="utf-8", newline="\n") as out:
    out.write("\n".join(lines))
print(f"generated: {out_path} ({len(sections)} components)")
