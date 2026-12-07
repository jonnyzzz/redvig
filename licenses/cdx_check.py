#!/usr/bin/env python3
"""Required-fields check for licenses/*.cdx.json (spec: specs/distribution/licenses.md).

Every file must parse as JSON, be a CycloneDX 1.6 BOM, and carry the required
content in metadata.component: name, exact version, supplier.name, purl (if one
exists), copyright, an externalReferences website link, one or more
licenses with an SPDX id (or name) and the full text in text.content, the
redvig:license-expression property, and at least one redvig:usage property
with a known value. No network access is required.
"""
import json
import re
import sys

ALLOWED_USAGE = {"bundled", "downloaded", "derived-source", "build-tool", "website"}

def fail(fpath, message):
    print(f"FAIL: {fpath}: {message}", file=sys.stderr)
    sys.exit(1)

def check(fpath):
    try:
        with open(fpath, "r", encoding="utf-8") as fh:
            doc = json.load(fh)
    except (OSError, json.JSONDecodeError) as exc:
        fail(fpath, f"not valid JSON: {exc}")

    if not isinstance(doc, dict):
        fail(fpath, "top level must be an object")
    if doc.get("bomFormat") != "CycloneDX":
        fail(fpath, "bomFormat must be 'CycloneDX'")
    spec = doc.get("specVersion")
    if not isinstance(spec, str) or not spec.startswith("1.6"):
        fail(fpath, f"specVersion must be '1.6', got {spec!r}")
    if not isinstance(doc.get("version"), int) or doc.get("version") < 1:
        fail(fpath, "version must be a positive integer")

    component = doc.get("metadata", {}).get("component")
    if not isinstance(component, dict):
        fail(fpath, "metadata.component is missing or not an object")

    name = component.get("name")
    if not isinstance(name, str) or not name.strip():
        fail(fpath, "component.name is missing")
    version = component.get("version")
    if not isinstance(version, str) or not version.strip():
        fail(fpath, "component.version is missing")

    supplier = component.get("supplier")
    if not isinstance(supplier, dict) or not isinstance(supplier.get("name"), str) or not supplier["name"].strip():
        fail(fpath, "component.supplier.name is missing")

    copyright = component.get("copyright")
    if not isinstance(copyright, str) or not copyright.strip():
        fail(fpath, "component.copyright is missing")

    purl = component.get("purl")
    if purl is not None and (not isinstance(purl, str) or not purl.startswith("pkg:")):
        fail(fpath, f"component.purl must be a pkg: URL, got {purl!r}")

    refs = component.get("externalReferences")
    if not isinstance(refs, list):
        fail(fpath, "component.externalReferences is missing or not a list")
    has_website = any(
        isinstance(r, dict) and r.get("type") == "website"
        and isinstance(r.get("url"), str) and r["url"].startswith("http")
        for r in refs
    )
    if not has_website:
        fail(fpath, "component.externalReferences is missing a website link")

    licenses_list = component.get("licenses")
    if not isinstance(licenses_list, list) or not licenses_list:
        fail(fpath, "component.licenses is missing or empty")
    for entry in licenses_list:
        license_obj = entry.get("license") if isinstance(entry, dict) else None
        if not isinstance(license_obj, dict):
            fail(fpath, "licenses entry is missing a license object")
        if not isinstance(license_obj.get("id"), str) and not isinstance(license_obj.get("name"), str):
            fail(fpath, "licenses entry is missing a license id or name")
        text = license_obj.get("text")
        if not isinstance(text, dict) or not isinstance(text.get("content"), str) or not text["content"].strip():
            fail(fpath, "licenses entry is missing the full text in text.content")

    properties = component.get("properties")
    if not isinstance(properties, list):
        fail(fpath, "component.properties is missing or not a list")
    expression = None
    usages = []
    for prop in properties:
        if not isinstance(prop, dict):
            continue
        if prop.get("name") == "redvig:license-expression":
            expression = prop.get("value")
        if prop.get("name") == "redvig:usage":
            usages.append(prop.get("value"))
    if not isinstance(expression, str) or not expression.strip():
        fail(fpath, "component.properties is missing redvig:license-expression")
    if not usages:
        fail(fpath, "component.properties is missing redvig:usage")
    for usage in usages:
        if usage not in ALLOWED_USAGE:
            fail(fpath, f"unknown redvig:usage value {usage!r}")

    return True

if __name__ == "__main__":
    if len(sys.argv) < 2:
        print("usage: cdx_check.py LICENSE_FILE...", file=sys.stderr)
        sys.exit(1)
    for fpath in sys.argv[1:]:
        check(fpath)
    print(f"OK: {len(sys.argv) - 1} CycloneDX 1.6 files")
