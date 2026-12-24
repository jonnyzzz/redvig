//! Checks `licenses/*.cdx.json` against the CycloneDX 1.6 schema, and for the content that
//! specs/distribution/licenses.md requires: name, exact version, supplier.name, copyright,
//! purl (if present), an externalReferences website link, licenses with an id (or
//! name) and the full text, the redvig:license-expression property, and at least
//! one redvig:usage property with a known value. Port of the former
//! cdx_check.sh + cdx_check.py: portable across platforms, no external tool.

// Copyright 2025-2026 Eugene Petrenko (mcp@jonnyzzz.com); Copyright 2025-2026 JetBrains.
// Use of this source code is governed by the Apache 2.0 license.

mod files;
mod schema;

use std::path::Path;

use schema::Schemas;
use serde_json::Value;

const ALLOWED_USAGE: [&str; 5] = ["bundled", "downloaded", "derived-source", "build-tool", "website"];

fn is_non_empty_string(v: &Value) -> bool {
    matches!(v, Value::String(s) if !s.trim().is_empty())
}

fn str_field<'a>(obj: &'a Value, key: &str) -> Option<&'a str> {
    obj.get(key).and_then(|v| v.as_str())
}

fn read(path: &Path) -> Value {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The CycloneDX 1.6 schema and the two that it refers to, pinned in MODULE.bazel.
fn schemas() -> Schemas {
    let name = |p: &Path| p.file_name().unwrap().to_str().unwrap().to_string();
    Schemas(files::data_files("SCHEMA_FILES").iter().map(|p| (name(p), read(p))).collect())
}

/// Every place where a file breaks the CycloneDX 1.6 schema.
fn check_schema(schemas: &Schemas, doc: &Value) -> Vec<String> {
    schemas.validate("bom-1.6.schema.json", doc)
}

/// Every error in what we require beyond the schema. Empty means valid.
fn check_content(doc: &Value) -> Vec<String> {
    let mut errors = Vec::new();

    if !doc.is_object() {
        return vec!["top level must be an object".into()];
    }
    if str_field(doc, "bomFormat") != Some("CycloneDX") {
        errors.push("bomFormat must be 'CycloneDX'".to_string());
    }
    let spec = str_field(doc, "specVersion");
    if !matches!(spec, Some(s) if s.starts_with("1.6")) {
        errors.push(format!("specVersion must be '1.6', got {:?}", spec));
    }
    let version = doc.get("version").and_then(|v| v.as_u64());
    if !matches!(version, Some(n) if n >= 1) {
        errors.push(format!("version must be a positive integer, got {:?}", doc.get("version")));
    }

    let component = match doc.get("metadata").and_then(|m| m.get("component")) {
        Some(c) if c.is_object() => c,
        _ => {
            errors.push("metadata.component is missing or not an object".into());
            return errors;
        }
    };

    if !matches!(component.get("name"), Some(v) if is_non_empty_string(v)) {
        errors.push("component.name is missing".to_string());
    }
    if !matches!(component.get("version"), Some(v) if is_non_empty_string(v)) {
        errors.push("component.version is missing".to_string());
    }

    let supplier_ok = matches!(component.get("supplier"), Some(s) if s.is_object() && is_non_empty_string(s.get("name").unwrap_or(&Value::Null)));
    if !supplier_ok {
        errors.push("component.supplier.name is missing".to_string());
    }

    if !matches!(component.get("copyright"), Some(v) if is_non_empty_string(v)) {
        errors.push("component.copyright is missing".to_string());
    }

    if let Some(purl) = component.get("purl") {
        let ok = matches!(purl, Value::String(s) if s.starts_with("pkg:"));
        if !ok {
            errors.push(format!("component.purl must be a pkg: URL, got {purl:?}"));
        }
    }

    let refs = component.get("externalReferences");
    if !matches!(refs, Some(Value::Array(_))) {
        errors.push("component.externalReferences is missing or not a list".to_string());
    } else {
        let has_website = refs.unwrap().as_array().unwrap().iter().any(|r| {
            matches!(r, Value::Object(o) if o.get("type").and_then(|t| t.as_str()) == Some("website")
                && o.get("url").and_then(|u| u.as_str()).is_some_and(|u| u.starts_with("http")))
        });
        if !has_website {
            errors.push("component.externalReferences is missing a website link".to_string());
        }
    }

    let licenses = component.get("licenses");
    match licenses {
        Some(Value::Array(list)) if !list.is_empty() => {
            for entry in list {
                let Some(lic_obj) = entry.get("license") else {
                    errors.push("licenses entry is missing a license object".to_string());
                    continue;
                };
                let has_id = matches!(lic_obj.get("id"), Some(Value::String(_)));
                let has_name = matches!(lic_obj.get("name"), Some(Value::String(_)));
                if !has_id && !has_name {
                    errors.push("licenses entry is missing a license id or name".to_string());
                }
                let text_ok = lic_obj
                    .get("text")
                    .and_then(|t| t.get("content"))
                    .is_some_and(|c| is_non_empty_string(c));
                if !text_ok {
                    errors.push("licenses entry is missing the full text in text.content".to_string());
                }
            }
        }
        _ => errors.push("component.licenses is missing or empty".to_string()),
    }

    let properties = match component.get("properties") {
        Some(Value::Array(list)) => list,
        _ => {
            errors.push("component.properties is missing or not a list".to_string());
            return errors;
        }
    };
    let mut expression: Option<&str> = None;
    let mut usages: Vec<String> = Vec::new();
    for prop in properties {
        let Some(obj) = prop.as_object() else { continue };
        match obj.get("name").and_then(|n| n.as_str()) {
            Some("redvig:license-expression") => expression = obj.get("value").and_then(|v| v.as_str()),
            Some("redvig:usage") => {
                if let Some(value) = obj.get("value").and_then(|v| v.as_str()) {
                    usages.push(value.to_string());
                } else {
                    usages.push(format!("not-a-string: {:?}", obj.get("value")));
                }
            }
            _ => {}
        }
    }
    if !expression.is_some_and(|e| !e.trim().is_empty()) {
        errors.push("component.properties is missing redvig:license-expression".to_string());
    }
    if usages.is_empty() {
        errors.push("component.properties is missing redvig:usage".to_string());
    }
    for usage in &usages {
        if !ALLOWED_USAGE.contains(&usage.as_str()) {
            errors.push(format!("unknown redvig:usage value {usage:?}"));
        }
    }

    errors
}

#[test]
fn every_license_file_carries_the_required_content() {
    let files = files::data_files("CDX_FILES");
    assert!(files.len() >= 5, "expected to find the license files, found {}", files.len());
    let schemas = schemas();
    let mut failed = vec![];
    for f in &files {
        let doc = read(f);
        let errors = [check_schema(&schemas, &doc), check_content(&doc)].concat();
        failed.extend(errors.iter().map(|e| format!("{}: {e}", f.file_name().unwrap().display())));
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

#[test]
fn the_schema_finds_what_the_content_check_does_not() {
    let schemas = schemas();
    let good = read(&files::data_files("CDX_FILES")[0]);
    let after = |pointer: &str, value: Value| {
        let mut doc = good.clone();
        let (parent, name) = pointer.rsplit_once('/').unwrap();
        doc.pointer_mut(parent).unwrap()[name] = value;
        assert_eq!(check_content(&doc), Vec::<String>::new(), "{pointer}");
        check_schema(&schemas, &doc).join("; ")
    };
    assert_eq!(after("/version", 2.into()), "");
    for (pointer, value, expected) in [
        ("/metadata/component/type", "program".into(), "/metadata/component/type: \"program\" is not one of"),
        ("/metadata/component/licence", "MIT".into(), "/metadata/component/licence: is not allowed"),
        ("/metadata/component/hashes", serde_json::json!([{ "alg": "SHA-256", "content": "12" }]), "does not match"),
        ("/metadata/component/licenses/0/license/id", "Apache 2".into(), "/metadata/component/licenses: fits 0"),
        ("/metadata/component/description", 1.into(), "is not of type \"string\""),
        ("/serialNumber", "1".into(), "/serialNumber: \"1\" does not match"),
    ] {
        let found = after(pointer, value);
        assert!(found.contains(expected), "{pointer}: {found}");
    }
}
