//! Required-fields check for `licenses/*.cdx.json` — the CycloneDX 1.6 rules in
//! specs/distribution/licenses.md: name, exact version, supplier.name, copyright,
//! purl (if present), an externalReferences website link, licenses with an id (or
//! name) and the full text, the redvig:license-expression property, and at least
//! one redvig:usage property with a known value. Port of the former
//! cdx_check.sh + cdx_check.py: portable across platforms, no external tool.

// Copyright 2025-2026 Eugene Petrenko (mcp@jonnyzzz.com); Copyright 2025-2026 JetBrains.
// Use of this source code is governed by the Apache 2.0 license.

use std::path::{Path, PathBuf};

use runfiles::find_runfiles_dir;
use serde_json::Value;

const ALLOWED_USAGE: [&str; 5] = ["bundled", "downloaded", "derived-source", "build-tool", "website"];

/// The directory the main repo's runfiles live under (the `_main` canonical
/// name in bzlmod), read from the `_repo_mapping` next to the runfiles tree.
fn main_repo_dir(dir: &Path, repo: &str) -> PathBuf {
    let mapping = std::fs::read_to_string(dir.join("_repo_mapping")).unwrap_or_default();
    for line in mapping.lines() {
        let mut parts = line.splitn(3, ',');
        let _source_repo = parts.next().unwrap_or("");
        let apparent = parts.next().unwrap_or("");
        let target = parts.next().unwrap_or("");
        if !apparent.is_empty() && !target.is_empty() && apparent == repo {
            return PathBuf::from(target);
        }
    }
    // `_main` is the universal canonical name of the main workspace.
    PathBuf::from("_main")
}

/// Paths of every `licenses/*.cdx.json` passed via the CDX_FILES env var.
/// Resolved through the Bazel runfiles tree, like the binary in the CLI
/// integration test.
fn data_files() -> Vec<PathBuf> {
    let raw = std::env::var("CDX_FILES").expect("CDX_FILES is not set: only Bazel sets this");
    let repo = option_env!("REPOSITORY_NAME").expect("REPOSITORY_NAME is not set: only Bazel sets this");
    let dir = find_runfiles_dir().expect("failed to locate Bazel runfiles");
    let main_dir = main_repo_dir(&dir, repo);
    raw.split(' ')
        .filter(|s| !s.trim().is_empty())
        .map(|p| dir.join(&main_dir).join(p))
        .collect()
}

fn is_non_empty_string(v: &Value) -> bool {
    matches!(v, Value::String(s) if !s.trim().is_empty())
}

fn str_field<'a>(obj: &'a Value, key: &str) -> Option<&'a str> {
    obj.get(key).and_then(|v| v.as_str())
}

/// Collect every validation error for one file. Empty means valid.
fn check(fpath: &Path) -> Vec<String> {
    let mut errors = Vec::new();

    let text = match std::fs::read_to_string(fpath) {
        Ok(t) => t,
        Err(e) => return vec![format!("not readable: {e}")],
    };
    let doc: Value = match serde_json::from_str(&text) {
        Ok(d) => d,
        Err(e) => return vec![format!("not valid JSON: {e}")],
    };
    if !doc.is_object() {
        return vec!["top level must be an object".into()];
    }
    if str_field(&doc, "bomFormat") != Some("CycloneDX") {
        errors.push("bomFormat must be 'CycloneDX'".to_string());
    }
    let spec = str_field(&doc, "specVersion");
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
    let files = data_files();
    assert!(files.len() >= 5, "expected to find the license files, found {}", files.len());

    let mut failed_files = 0usize;
    for f in &files {
        let errors = check(f);
        for msg in &errors {
            println!("FAIL: {}: {msg}", f.display());
        }
        if !errors.is_empty() {
            failed_files += 1;
        }
    }
    assert!(
        failed_files == 0,
        "{failed_files} license file(s) failed validation (see FAIL lines above)"
    );
}
