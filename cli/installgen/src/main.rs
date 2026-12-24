//! installgen - the generator for the redvig install scripts.
//!
//! Modes, per specs/distribution/install-scripts.md:
//! - `render` - pure: templates + the effective version + the module table
//!   (dist/install/modules.json) -> install.sh + install.ps1. No network, no disk
//!   access beyond the declared inputs.
//! - `validate` - release-time: given the archives (local files), checks size, SHA-256,
//!   path existence, and the module license id. Not needed in default runs.
//! - `script-id` - given a rendered script: verifies the script ID (the ID occurs
//!   exactly twice — once in the header and once in the canonical handoff literal —
//!   and matches the recomputed digest from the bytes) and exits 1 on a mismatch.
//!   Prints the verified ID on stdout.
//! - `release-match` - given the rendered scripts and the release dir: verifies the
//!   scripts, then compares the recomputed IDs with dist/install/release/script-ids.txt
//!   and requires both signatures. Before the first release (no version.txt and no
//!   script-ids.txt), only checks that no `*.sig` is committed.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const POSIX_PLATFORMS: [&str; 3] = ["linux-x64", "linux-arm64", "macos-arm64"];
const WINDOWS_PLATFORMS: [&str; 2] = ["windows-x64", "windows-arm64"];
const ALL_PLATFORMS: [&str; 5] = [
    "linux-x64",
    "linux-arm64",
    "macos-arm64",
    "windows-x64",
    "windows-arm64",
];

/// The zero placeholder the generator substitutes for the script ID in both
/// places (header + handoff literal) before hashing. The committed digest is
/// always 64 lowercase hex chars, exactly the same length.
const SCRIPT_ID_ZEROES: &str = "0000000000000000000000000000000000000000000000000000000000000000";

// ---------------------------------------------------------------------------
// SHA-256 (FIPS 180-4), pure Rust — used by the render, script-id and
// release-match modes. Kept dependency-free on purpose: the generator runs
// in the build and in the test lanes on every target.

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

/// SHA-256 of `data` as a lowercase hex digest (64 chars).
fn sha256_hex(data: &[u8]) -> String {
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
    ];

    let bit_len = (data.len() as u64) * 8;
    let mut padded = data.to_vec();
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for block in padded.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([block[i * 4], block[i * 4 + 1], block[i * 4 + 2], block[i * 4 + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }

        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
            (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let t1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(SHA256_K[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut out = String::with_capacity(64);
    for word in h {
        out.push_str(&format!("{word:08x}"));
    }
    out
}

/// 64 lowercase hex characters, exactly the script-ID shape.
fn is_valid_installer_id(id: &str) -> bool {
    id.len() == 64 && id.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let Some(subcommand) = args.get(1) else {
        eprintln!("usage: installgen <render|validate|script-id|release-match> [--flags]");
        eprintln!("  render:  (--version <v> | --version-file <f>) --modules <modules.json> --template-sh <f> --template-ps <f> --out-sh <f> --out-ps <f>");
        eprintln!("  validate: --modules <modules.json> --archives-dir <dir> --licenses-dir <dir>");
        eprintln!("  script-id: <file> (prints the verified script ID)");
        eprintln!("  release-match: --sh <file> --ps <file> --release-dir <dir>");
        return ExitCode::from(2);
    };
    let result = match subcommand.as_str() {
        "render" => parse_flags(&args[2..]).and_then(render_mode),
        "validate" => parse_flags(&args[2..]).and_then(validate_mode),
        "script-id" => script_id_mode(&args[2..]),
        "release-match" => parse_flags(&args[2..]).and_then(release_match_mode),
        _ => Err(format!("unknown subcommand '{subcommand}' (expected render, validate, script-id or release-match)")),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("installgen: {e}");
            ExitCode::from(1)
        }
    }
}

// ---------------------------------------------------------------------------
// arguments

fn parse_flags(argv: &[String]) -> Result<BTreeMap<String, Vec<String>>, String> {
    let mut map = BTreeMap::new();
    let mut i = 0;
    while i < argv.len() {
        let flag = argv[i].strip_prefix("--").ok_or_else(|| format!("unexpected argument '{}'", argv[i]))?;
        if i + 1 >= argv.len() {
            return Err(format!("missing value for --{flag}"));
        }
        map.entry(flag.to_string()).or_insert_with(Vec::new).push(argv[i + 1].clone());
        i += 2;
    }
    Ok(map)
}

fn flag_value<'a>(flags: &'a BTreeMap<String, Vec<String>>, name: &'a str) -> Result<&'a str, String> {
    flags.get(name).and_then(|v| v.first()).map(|s| s.as_str()).ok_or_else(|| format!("required --{name} not provided"))
}

// ---------------------------------------------------------------------------
// the module table (modules.json)

#[derive(Debug, Default, Clone)]
struct ModuleRowRaw {
    id: Option<String>,
    version: Option<String>,
    url: Option<String>,
    sha256: Option<String>,
    size: Option<serde_json::Value>,
    format: Option<String>,
    path: Option<String>,
    license: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
struct ValidRow {
    id: String,
    version: String,
    url: String,
    sha256: String,
    size: u64,
    format: String,
    path: String,
    /// `None` for the core, required for third-party modules.
    license: Option<String>,
}

#[derive(Debug)]
struct ValidTable {
    /// Sorted platform ids (BTreeMap order) -> validated rows, in table order.
    platforms: BTreeMap<String, Vec<ValidRow>>,
}

/// The effective version: a base major with an optional `-dev` suffix or
/// `.<suffix>` (`0-dev`, `0.42.1-gabcdef123456`). The build registers the
/// suffix with `--//cli:version_suffix` (see cli/version.bzl); the rule fails
/// the build on a bad suffix, so the generator just checks the charset.
fn is_valid_effective_version(v: &str) -> bool {
    !v.is_empty()
        && v.len() <= 128
        && v.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
}

/// The archive filename for a module row: the basename of the row's URL, which
/// is the release archive name (`redvig-<version>-<platform>.<format>`).
fn archive_filename(row: &ValidRow, what: &str) -> Result<String, String> {
    let url = row.url.trim();
    let basename = url.rsplit('/').next().unwrap_or("");
    if basename.is_empty() {
        return Err(format!("{what}: url '{url}' has no file name"));
    }
    if basename.contains('\0') || basename.contains('/') || basename.contains('\\') {
        return Err(format!("{what}: url '{url}' has a non-plain file name ('{basename}')"));
    }
    Ok(basename.to_string())
}

fn is_valid_id(id: &str) -> bool {
    let mut chars = id.chars();
    match chars.next() {
        Some(c) if c.is_ascii_lowercase() => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn is_valid_version(v: &str) -> bool {
    !v.is_empty() && v.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '+' || c == '-')
}

fn is_valid_license_id(s: &str) -> bool {
    !s.is_empty() && is_valid_id(s)
}

/// A non-negative 32-or-64 bit integer means the size is present and integral.

/// A path is valid only as a relative, slash-separated path: no absolute form
/// (POSIX, Windows drive letter, leading/trailing slash or backslash) and no
/// `..` segment.
fn check_path(path: &str) -> Result<(), String> {
    if path.is_empty() {
        return Err("path must not be empty".into());
    }
    if path.contains('\0') || path.contains('\n') || path.contains('\r') {
        return Err(format!("path contains control characters: '{path}'"));
    }
    let first = path.as_bytes()[0];
    if first == b'/' || first == b'\\' {
        return Err(format!("path must be relative (got '{path}')"));
    }
    // Windows absolute: drive letter + separator, or UNC.
    let bytes = path.as_bytes();
    let drive_letter_absolute = bytes.len() >= 2
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':';
    if drive_letter_absolute || path.starts_with("//") || path.starts_with("\\") {
        return Err(format!("path must be relative (got '{path}')"));
    }
    for segment in path.split(['/', '\\']) {
        if segment == ".." {
            return Err(format!("path must not contain '..' segments (got '{path}')"));
        }
    }
    Ok(())
}

fn valid_version_for(platform: &str) -> bool {
    ALL_PLATFORMS.contains(&platform)
}

/// Our own modules: the core and the IDE plugin. Any other is third-party and names its license.
const OWN_MODULES: &[&str] = &["redvig", "intellij"];

/// Validate the shape of one row. Returns the validated row or an error message.
fn validate_row(platform: &str, row: &ModuleRowRaw) -> Result<ValidRow, String> {
    let label = || format!("{platform} module");
    let id = row.id.as_deref().ok_or_else(|| format!("{}: missing 'id'", label()))?;
    if !is_valid_id(id) {
        return Err(format!("{}: bad id '{id}' (must match [a-z][a-z0-9-]*)", label()));
    }
    let version = row.version.as_deref().ok_or_else(|| format!("{platform}/{id}: missing 'version'"))?;
    if !is_valid_version(version) {
        return Err(format!("{platform}/{id}: bad version '{version}' (must match [A-Za-z0-9._+-]+)"));
    }
    let url = row.url.as_deref().ok_or_else(|| format!("{platform}/{id}: missing 'url'"))?;
    if !url.starts_with("https://") {
        return Err(format!("{platform}/{id}: url must be an absolute https:// URL (got '{url}')"));
    }
    if url.contains("latest") {
        return Err(format!("{platform}/{id}: url must name a fixed release (never 'latest'): '{url}'"));
    }
    if url.chars().any(|c| c.is_control()) {
        return Err(format!("{platform}/{id}: url contains control characters: '{url}'"));
    }
    let sha256 = row.sha256.as_deref().ok_or_else(|| format!("{platform}/{id}: missing 'sha256'"))?;
    if sha256.len() != 64 || !sha256.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()) {
        return Err(format!("{platform}/{id}: sha256 must be 64 lowercase hex characters (got '{sha256}')"));
    }
    let size = match row.size.as_ref() {
        None => return Err(format!("{platform}/{id}: missing 'size'")),
        Some(serde_json::Value::Number(n)) if n.as_u64().is_some() => n.as_u64().unwrap(),
        Some(_) => return Err(format!("{platform}/{id}: size must be an integer number of bytes")),
    };
    let format = row.format.as_deref().ok_or_else(|| format!("{platform}/{id}: missing 'format'"))?;
    let is_windows = platform.starts_with("windows-");
    match format {
        "zip" => {
            if !is_windows {
                return Err(format!("{platform}/{id}: zip archives are only for Windows platforms (got format 'zip')"));
            }
        }
        "tar.gz" => {
            if is_windows {
                return Err(format!("{platform}/{id}: tar.gz archives are only for POSIX platforms (got format 'tar.gz')"));
            }
        }
        _ => {
            return Err(format!("{platform}/{id}: unknown archive format '{format}' (expected 'zip' or 'tar.gz')"));
        }
    }
    let path = row.path.as_deref().ok_or_else(|| format!("{platform}/{id}: missing 'path'"))?;
    check_path(path).map_err(|e| format!("{platform}/{id}: {e}"))?;
    let license = match row.license.clone() {
        Some(l) => {
            if !is_valid_license_id(&l) {
                return Err(format!("{platform}/{id}: bad license id '{l}' (must match [a-z][a-z0-9-]*)"));
            }
            if OWN_MODULES.contains(&id) {
                return Err(format!("{platform}/{id}: our own module has no third-party license (got '{l}')"));
            }
            Some(l)
        }
        None => {
            if !OWN_MODULES.contains(&id) {
                return Err(format!("{platform}/{id}: a third-party module must carry a license id"));
            }
            None
        }
    };
    Ok(ValidRow { id: id.to_string(), version: version.to_string(), url: url.to_string(), sha256: sha256.to_string(), size, format: format.to_string(), path: path.to_string(), license })
}

/// Parse and validate the module table. Every platform must be present, exactly
/// the five, each carrying a `redvig` module, with per-platform-unique ids.
fn validate_table(json_text: &str) -> Result<ValidTable, String> {
    let root: serde_json::Value = serde_json::from_str(json_text)
        .map_err(|e| format!("invalid modules.json: {e}"))?;
    let platforms = root
        .get("platforms")
        .and_then(|p| p.as_object())
        .ok_or_else(|| "invalid modules.json: missing the 'platforms' object".to_string())?;

    let mut unknown: Vec<&str> = platforms
        .keys()
        .map(|k| k.as_str())
        .filter(|k| !valid_version_for(k))
        .collect();
    unknown.sort_unstable();
    if !unknown.is_empty() {
        return Err(format!("unsupported platforms in modules.json: {}", unknown.join(", ")));
    }
    let mut missing: Vec<&str> = ALL_PLATFORMS.iter().filter(|k| !platforms.contains_key(**k)).copied().collect();
    missing.sort_unstable();
    if !missing.is_empty() {
        return Err(format!("modules.json is missing platforms: {}", missing.join(", ")));
    }

    let mut valid = BTreeMap::new();
    for (platform, raw_rows) in platforms {
        let raw_rows = raw_rows
            .as_array()
            .ok_or_else(|| format!("platform '{platform}': value must be an array of modules"))?;
        if raw_rows.is_empty() {
            return Err(format!("platform '{platform}' has no modules"));
        }
        let mut seen = std::collections::BTreeMap::new();
        let mut rows = Vec::new();
        let mut has_redvig = false;
        for raw in raw_rows {
            let row = parse_row(platform, raw)?;
            let row = validate_row(platform, &row)?;
            if seen.insert(row.id.clone(), ()).is_some() {
                return Err(format!("platform '{platform}': module id '{}' is listed twice", row.id));
            }
            if row.id == "redvig" {
                has_redvig = true;
            }
            rows.push(row);
        }
        if !has_redvig {
            return Err(format!("platform '{platform}' has no 'redvig' core module"));
        }
        valid.insert(platform.clone(), rows);
    }
    Ok(ValidTable { platforms: valid })
}

fn parse_row(platform: &str, raw: &serde_json::Value) -> Result<ModuleRowRaw, String> {
    let obj = raw
        .as_object()
        .ok_or_else(|| format!("platform '{platform}': each module must be an object"))?;
    let str_field = |name: &str| -> Result<Option<String>, String> {
        match obj.get(name) {
            None | Some(serde_json::Value::Null) => Ok(None),
            Some(serde_json::Value::String(s)) => Ok(Some(s.clone())),
            Some(_) => Err(format!("platform '{platform}': field '{name}' must be a string")),
        }
    };
    let size_field = match obj.get("size") {
        None | Some(serde_json::Value::Null) => None,
        Some(serde_json::Value::Number(n)) => Some(serde_json::Value::Number(n.clone())),
        Some(_) => return Err(format!("platform '{platform}': field 'size' must be an integer number of bytes")),
    };
    Ok(ModuleRowRaw {
        id: str_field("id")?,
        version: str_field("version")?,
        url: str_field("url")?,
        sha256: str_field("sha256")?,
        size: size_field,
        format: str_field("format")?,
        path: str_field("path")?,
        license: str_field("license")?,
    })
}

// ---------------------------------------------------------------------------
// rendering (pure)

/// Escape a literal for a single-quoted shell string.
fn q_sh(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

/// Escape a literal for a single-quoted PowerShell string.
fn q_ps(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

fn render_platform_case_sh(table: &ValidTable) -> String {
    let mut out = String::new();
    for platform in POSIX_PLATFORMS {
        let Some(rows) = table.platforms.get(platform) else { continue };
        out.push_str(&format!("    {platform})\n"));
        out.push_str(&format!("      mod_count={}\n", rows.len()));
        for (i, r) in rows.iter().enumerate() {
            let n = i + 1;
            out.push_str(&format!("      mod_{n}_id={}\n", q_sh(&r.id)));
            out.push_str(&format!("      mod_{n}_version={}\n", q_sh(&r.version)));
            out.push_str(&format!("      mod_{n}_url={}\n", q_sh(&r.url)));
            out.push_str(&format!("      mod_{n}_sha256={}\n", q_sh(&r.sha256)));
            out.push_str(&format!("      mod_{n}_format={}\n", q_sh(&r.format)));
            out.push_str(&format!("      mod_{n}_path={}\n", q_sh(&r.path)));
            out.push_str(&format!("      mod_{n}_license={}\n", q_sh(r.license.as_deref().unwrap_or(""))));
        }
        out.push_str("      ;;\n");
    }
    out
}

fn render_platform_table_ps(table: &ValidTable) -> String {
    let mut out = String::from("$Table = @{\n");
    for platform in WINDOWS_PLATFORMS {
        let Some(rows) = table.platforms.get(platform) else { continue };
        out.push_str(&format!("  {} = @(\n", q_ps(platform)));
        for r in rows {
            out.push_str(&format!(
                "    @{{ id = {id}; version = {version}; url = {url}; sha256 = {sha256}; format = {format}; path = {path}; license = {license} }}\n",
                id = q_ps(&r.id),
                version = q_ps(&r.version),
                url = q_ps(&r.url),
                sha256 = q_ps(&r.sha256),
                format = q_ps(&r.format),
                path = q_ps(&r.path),
                license = q_ps(r.license.as_deref().unwrap_or("")),
            ));
        }
        out.push_str("  )\n");
    }
    out.push_str("}\n");
    out
}

fn render_script(template: &str, subs: &[(&str, &str)], name: &str) -> Result<String, String> {
    let mut out = template.to_string();
    for (key, value) in subs {
        out = out.replace(&format!("@@{key}@@"), value);
    }
    // The only placeholder allowed to survive is @@SCRIPT_ID@@: the render
    // pipeline replaces it itself (with zeros, then with the derived digest).
    if let Some(leftover) = regex_placeholder_beyond_script_id(&out) {
        return Err(format!("unresolved placeholder {leftover} in {name}"));
    }
    for (i, ch) in out.char_indices() {
        if !ch.is_ascii() {
            return Err(format!("{name} must be ASCII-only; first non-ASCII character at index {i}: U+{:04X}", ch as u32));
        }
    }
    Ok(out)
}

/// Scan for any @@...@@ placeholder other than @@SCRIPT_ID@@ (which the
/// render pipeline handles). Returns the first offending one.
fn regex_placeholder_beyond_script_id(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i + 2 < bytes.len() {
        if bytes[i] == b'@' && bytes[i + 1] == b'@' {
            let rest = &text[i + 2..];
            if let Some(end) = rest.find("@@") {
                let inner = &rest[..end];
                if !inner.is_empty() && inner.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                    let placeholder = format!("@@{inner}@@");
                    if placeholder != "@@SCRIPT_ID@@" {
                        return Some(placeholder);
                    }
                }
            }
        }
        i += 1;
    }
    None
}

/// Render the final bytes of one script: the template is substituted with the
/// version, the module table, and the 64 ASCII zeros standing in for the
/// script ID (in both places: the header and the literal handed to the core).
/// The line endings are fixed (LF for install.sh, CRLF for install.ps1,
/// independent of the checkout) and the script ID is derived from those bytes
/// (specs/distribution/signing.md): replace each run of 64 zeros with the
/// lowercase hex digest of the zero-rendered bytes.
fn render_scripts(
    version: &str,
    table: &ValidTable,
    template_sh: &str,
    template_ps: &str,
) -> Result<(String, String), String> {
    let sh_raw = render_script(
        template_sh,
        &[
            ("VERSION", version),
            ("PLATFORM_CASE_SH", &render_platform_case_sh(table)),
        ],
        "install.sh",
    )?;
    let sh = finalize_script(&sh_raw, "install.sh", false)?;
    let ps_raw = render_script(
        template_ps,
        &[
            ("VERSION", version),
            ("PLATFORM_TABLE_PS", &render_platform_table_ps(table)),
        ],
        "install.ps1",
    )?;
    let ps = finalize_script(&ps_raw, "install.ps1", true)?;
    Ok((sh, ps))
}

/// Normalize line endings to the final bytes, then replace the two zero runs
/// (in the header and the handoff literal) with the script ID derived from the
/// zero-rendered bytes. Fails if the template did not carry exactly two
/// @@SCRIPT_ID@@ placeholders. The placeholder positions are tracked while the
/// zeros are substituted, so a sha256 value that happens to be all zeros is
/// never mistaken for a placeholder.
fn finalize_script(script: &str, name: &str, crlf: bool) -> Result<String, String> {
    let normalized = if crlf { to_crlf(script) } else { to_lf_normal(script) };
    let mut spans: Vec<usize> = Vec::new();
    let mut out = String::with_capacity(normalized.len());
    let mut pos = 0;
    loop {
        match normalized[pos..].find("@@SCRIPT_ID@@") {
            None => {
                out.push_str(&normalized[pos..]);
                break;
            }
            Some(i) => {
                let start = pos + i;
                out.push_str(&normalized[pos..start]);
                let span_start = out.len();
                out.push_str(SCRIPT_ID_ZEROES);
                spans.push(span_start);
                pos = start + "@@SCRIPT_ID@@".len();
            }
        }
    }
    if spans.len() != 2 {
        return Err(format!(
            "{name}: expected the script ID placeholder in exactly 2 places (header and handoff); found {}",
            spans.len()
        ));
    }
    let digest = sha256_hex(out.as_bytes());
    // Every replacement is 64 chars -> 64 chars, so spans stay valid.
    for &start in spans.iter() {
        out.replace_range(start..start + SCRIPT_ID_ZEROES.len(), &digest);
    }
    Ok(out)
}

/// Normalise a rendered script to LF line endings (idempotent).
fn to_lf_normal(s: &str) -> String {
    s.replace("\r\n", "\n").replace('\r', "\n")
}

fn render_mode(flags: BTreeMap<String, Vec<String>>) -> Result<(), String> {
    let version = match flags.get("version-file") {
        Some(v) => {
            let path = v.first().ok_or_else(|| "--version-file needs a path".to_string())?;
            let raw = fs::read_to_string(path)
                .map_err(|e| format!("cannot read VERSION file '{path}': {e}"))?;
            raw.trim().to_string()
        }
        None => flag_value(&flags, "version")?.to_string(),
    };
    if version.is_empty() {
        return Err("the version is empty".into());
    }
    if !is_valid_effective_version(&version) {
        return Err(format!(
            "the version '{version}' must contain only [0-9A-Za-z.-] (the effective-version charset, e.g. 0-dev or 0.42.1-gabcdef123456)"
        ));
    }
    let modules_path = flag_value(&flags, "modules")?;
    let template_sh_path = flag_value(&flags, "template-sh")?;
    let template_ps_path = flag_value(&flags, "template-ps")?;
    let out_sh_path = flag_value(&flags, "out-sh")?;
    let out_ps_path = flag_value(&flags, "out-ps")?;

    let modules_text = fs::read_to_string(modules_path)
        .map_err(|e| format!("cannot read modules.json '{modules_path}': {e}"))?;
    let table = validate_table(&modules_text)?;

    let template_sh = fs::read_to_string(template_sh_path)
        .map_err(|e| format!("cannot read template '{template_sh_path}': {e}"))?;
    let template_ps = fs::read_to_string(template_ps_path)
        .map_err(|e| format!("cannot read template '{template_ps_path}': {e}"))?;

    // render_scripts writes the final bytes itself: LF for install.sh and CRLF
    // for install.ps1, independent of the checkout — and derives the script ID
    // from those bytes (specs/distribution/signing.md).
    let (sh, ps) = render_scripts(&version, &table, &template_sh, &template_ps)?;
    fs::write(out_sh_path, &sh).map_err(|e| format!("cannot write '{out_sh_path}': {e}"))?;
    fs::write(out_ps_path, &ps).map_err(|e| format!("cannot write '{out_ps_path}': {e}"))?;
    Ok(())
}

/// Normalise a rendered script to CRLF line endings (idempotent).
fn to_crlf(s: &str) -> String {
    s.replace("\r\n", "\n").replace('\n', "\r\n")
}

// ---------------------------------------------------------------------------
// validation (release-time)

/// Compute the SHA-256 of a file with the host's `sha256sum`/`shasum`.
fn sha256_of(path: &Path) -> Result<String, String> {
    let path_str = path.to_string_lossy().to_string();
    let out = std::process::Command::new("sha256sum")
        .arg(&path_str)
        .output()
        .or_else(|_| std::process::Command::new("shasum").args(["-a", "256", &path_str]).output())
        .map_err(|e| format!("cannot run sha256sum or shasum: {e}"))?;
    if !out.status.success() {
        return Err(format!("sha256sum failed: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let hash = text.split_whitespace().next().ok_or_else(|| "sha256sum produced no output".to_string())?;
    if !hash.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()) || hash.len() != 64 {
        return Err(format!("unexpected sha256sum output: '{text}'"));
    }
    Ok(hash.to_string())
}

/// List the entries of an archive (root-relative) with the host's tar/unzip.
fn archive_entries(archive: &Path, format: &str) -> Result<Vec<String>, String> {
    let (cmd, args): (&str, Vec<&str>) = match format {
        "tar.gz" => ("tar", vec!["-tzf", "$1"]),
        "zip" => ("unzip", vec!["-Z1", "$1"]),
        other => return Err(format!("unsupported archive format '{other}'")),
    };
    let path = archive.to_string_lossy().to_string();
    let args: Vec<String> = args.iter().map(|a| if *a == "$1" { path.clone() } else { a.to_string() }).collect();
    let out = std::process::Command::new(cmd)
        .args(&args)
        .output()
        .map_err(|e| format!("cannot run {cmd}: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "{cmd} failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect())
}

fn validate_mode(flags: BTreeMap<String, Vec<String>>) -> Result<(), String> {
    let modules_path = flag_value(&flags, "modules")?;
    let archives_dir = flag_value(&flags, "archives-dir")?;
    let licenses_dir = flag_value(&flags, "licenses-dir")?;

    let modules_text = fs::read_to_string(modules_path)
        .map_err(|e| format!("cannot read modules.json '{modules_path}': {e}"))?;
    let table = validate_table(&modules_text)?;

    let archives_dir = PathBuf::from(archives_dir);
    let licenses_dir = PathBuf::from(licenses_dir);

    let mut problems: Vec<String> = Vec::new();
    let mut checked = 0usize;
    for platform in ALL_PLATFORMS {
        let rows = &table.platforms[platform];
        for row in rows {
            checked += 1;
            let what = format!("{platform}/{id}", id = row.id);
            let filename = archive_filename(&row, &what)?;
            let archive = archives_dir.join(filename);
            if !archive.is_file() {
                problems.push(format!("{what}: missing archive '{}'", archive.display()));
                continue;
            }
            let length = archive.metadata().map(|m| m.len()).unwrap_or(0);
            if length != row.size {
                problems.push(format!("{what}: size mismatch: manifest says {} B, archive is {} B", row.size, length));
            }
            let hash = sha256_of(&archive)?;
            if hash != row.sha256 {
                problems.push(format!("{what}: SHA-256 mismatch: manifest expects {}, archive is {hash}", row.sha256));
            }
            let entries = archive_entries(&archive, &row.format)?;
            if !entries.iter().any(|e| e == &row.path) {
                problems.push(format!("{what}: path '{}' not found in '{}' (entries: {})", row.path, archive.display(), entries.join(", ")));
            }
            if !OWN_MODULES.contains(&row.id.as_str()) {
                let license = row.license.as_deref().unwrap().to_string();
                let file = licenses_dir.join(format!("{license}.cdx.json"));
                if !file.is_file() {
                    problems.push(format!("{what}: license id '{license}' has no file at '{}'", file.display()));
                }
            }
        }
    }

    if problems.is_empty() {
        println!("OK: {checked} modules validated over {}/{}", archives_dir.display(), ALL_PLATFORMS.join(","));
        Ok(())
    } else {
        Err(format!("{} problem(s):\n  - {}", problems.len(), problems.join("\n  - ")))
    }
}

// ---------------------------------------------------------------------------
// script ID verification (specs/distribution/signing.md)

const MAX_SCRIPT_BYTES: usize = 1_048_576; // 1 MiB

/// The header line form, exactly what the generator writes:
/// `# redvig-release: script=<install.sh|install.ps1> script-id=<sha256>`.
/// The header is line 2 of install.sh, line 1 of install.ps1.
fn parse_header(content: &str) -> Result<(String, String), String> {
    let lines: Vec<&str> = content.lines().collect();
    if lines.is_empty() {
        return Err("script is empty (no header)".into());
    }
    // install.sh starts with a shebang, so its header is line 2; install.ps1
    // carries the header at line 1.
    let header_line = if lines[0].starts_with("#!") {
        lines.get(1).ok_or_else(|| "install.sh is missing line 2 (the header)".to_string())?
    } else {
        lines[0]
    };
    let header = header_line.trim_end();
    let rest = header
        .strip_prefix("# redvig-release: ")
        .ok_or_else(|| "missing header line '# redvig-release: ...'".to_string())?;
    let (script_part, id) = rest
        .split_once(" script-id=")
        .ok_or_else(|| "header is missing the script-id field".to_string())?;
    let script = script_part
        .strip_prefix("script=")
        .ok_or_else(|| "header is missing the script field".to_string())?;
    if script != "install.sh" && script != "install.ps1" {
        return Err(format!("header names an unexpected script '{script}'"));
    }
    if !is_valid_installer_id(id) {
        return Err(format!("header script-id is not 64 lowercase hex characters: '{id}'"));
    }
    Ok((script.to_string(), id.to_string()))
}

/// Extract the ID from the canonical handoff literal (specs/distribution/signing.md):
/// `REDVIG_INSTALL_SCRIPT_ID='<id>'` in install.sh and
/// `'REDVIG_INSTALL_SCRIPT_ID', '<id>'` in install.ps1. The ID is exactly 64 lowercase
/// hex characters, as the generator writes it.
fn handoff_id(content: &str, script: &str) -> Result<String, String> {
    let prefix = match script {
        "install.sh" => "REDVIG_INSTALL_SCRIPT_ID='",
        "install.ps1" => "'REDVIG_INSTALL_SCRIPT_ID', '",
        _ => return Err(format!("unknown script '{script}'")),
    };
    let start = content
        .find(prefix)
        .ok_or_else(|| format!("missing the canonical handoff literal: {prefix}<id>'"))?;
    let rest = &content[start + prefix.len()..];
    let hex_len = rest
        .chars()
        .take_while(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        .count();
    if hex_len != 64 || rest.as_bytes().get(64) != Some(&b'\'') {
        return Err(format!(
            "the handoff literal does not carry a 64-character lowercase hex ID: {prefix}<id>'"
        ));
    }
    Ok(rest[..64].to_string())
}

/// Recompute the script ID from a script's bytes: replace every occurrence of
/// the embedded ID with 64 zeros and hash the result (specs/distribution/signing.md).
fn recompute_script_id(content: &str, embedded: &str) -> String {
    let zeroed = content.replace(embedded, SCRIPT_ID_ZEROES);
    sha256_hex(zeroed.as_bytes())
}

/// Verify one rendered script: the header is where the spec says it lives, the
/// filename matches the header's script name (if the basename is recognizable),
/// the ID occurs exactly twice — once in the header field and once in the
/// canonical handoff form, with the same ID — and the embedded ID recomputes
/// from the bytes. Returns the verified ID.
fn verify_script(file_hint: &str, content: &str) -> Result<String, String> {
    if content.len() > MAX_SCRIPT_BYTES {
        return Err(format!("script exceeds the {} byte limit", MAX_SCRIPT_BYTES));
    }
    let base = Path::new(file_hint)
        .file_name()
        .map(|b| b.to_string_lossy().to_string())
        .unwrap_or_default();
    let (script, embedded) = parse_header(content)?;
    if base == "install.sh" && script != "install.sh" {
        return Err(format!("header names install.ps1 but the file is install.sh"));
    }
    if base == "install.ps1" && script != "install.ps1" {
        return Err(format!("header names install.sh but the file is install.ps1"));
    }
    // The ID occurs exactly twice: once in the header field and once in the
    // canonical handoff form, with the same ID (specs/distribution/signing.md).
    let handoff = handoff_id(content, &script)?;
    if handoff != embedded {
        return Err(format!("handoff ID {handoff} differs from header ID {embedded}"));
    }
    let occurrences = content.matches(&embedded).count();
    if occurrences != 2 {
        return Err(format!(
            "script ID occurs {occurrences} times; expected exactly 2 (header and handoff)"
        ));
    }
    let recomputed = recompute_script_id(content, &embedded);
    if recomputed != embedded {
        return Err(format!("script ID mismatch: embedded {embedded}, recomputed {recomputed}"));
    }
    Ok(embedded)
}

/// Verify one script file on disk. Returns the verified script ID.
fn script_id_of(path: &str) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|e| format!("cannot read '{path}': {e}"))?;
    let content = String::from_utf8(bytes)
        .map_err(|_| format!("'{path}' is not valid UTF-8 text"))?;
    verify_script(path, &content)
}

fn script_id_mode(argv: &[String]) -> Result<(), String> {
    let file = argv.first().ok_or_else(|| {
        "usage: installgen script-id <file> (recompute + verify the embedded script ID)".to_string()
    })?;
    let id = script_id_of(file)?;
    println!("{id}");
    Ok(())
}

/// Compare the rendered scripts' IDs with dist/install/release/script-ids.txt
/// (lines `install.sh <id>` / `install.ps1 <id>`), per specs/distribution/release-process.md § PR check.
/// Every release is signed, so both `*.sig` files must be there too. Before the first
/// release, fail only if any `*.sig` is committed in the release dir.
fn release_match_mode(flags: BTreeMap<String, Vec<String>>) -> Result<(), String> {
    let sh_path = flag_value(&flags, "sh")?;
    let ps_path = flag_value(&flags, "ps")?;
    let release_dir = flag_value(&flags, "release-dir")?;

    let sh_id = script_id_of(sh_path).map_err(|e| format!("install.sh: {e}"))?;
    let ps_id = script_id_of(ps_path).map_err(|e| format!("install.ps1: {e}"))?;

    let dir = Path::new(release_dir);
    let ids_file = dir.join("script-ids.txt");
    if ids_file.is_file() || dir.join("version.txt").is_file() {
        let text = fs::read_to_string(&ids_file)
            .map_err(|e| format!("cannot read '{}': {e}", ids_file.display()))?;
        let mut committed: std::collections::BTreeMap<&str, String> = std::collections::BTreeMap::new();
        for (i, raw_line) in text.lines().enumerate() {
            let line = raw_line.trim();
            if line.is_empty() {
                continue;
            }
            let mut parts = line.split_whitespace();
            let script = parts.next().unwrap_or("");
            let id = parts.next().unwrap_or("");
            if script.is_empty() || id.is_empty() || !is_valid_installer_id(id)
                || script != "install.sh" && script != "install.ps1"
                || parts.next().is_some()
            {
                return Err(format!(
                    "script-ids.txt line {}: expected 'install.sh <id>' or 'install.ps1 <id>' (got '{line}')",
                    i + 1
                ));
            }
            if committed.insert(script, id.to_string()).is_some() {
                return Err(format!("script-ids.txt line {}: duplicate line for {script}", i + 1));
            }
        }
        let mut problems: Vec<String> = Vec::new();
        for (script, id) in [("install.sh", &sh_id), ("install.ps1", &ps_id)] {
            match committed.get(script) {
                None => problems.push(format!("script-ids.txt has no line for {script}")),
                Some(committed_id) if committed_id != id => problems.push(format!(
                    "{script}: rendered ID {id} != script-ids.txt {committed_id}"
                )),
                _ => {}
            }
            // This tool has no keys: //dist/install:release_match_test and the site test verify the signature.
            if !dir.join(format!("{script}.sig")).is_file() {
                problems.push(format!("{script}.sig is missing: every release is signed"));
            }
        }
        if !problems.is_empty() {
            return Err(format!(
                "{problems}\n\nSee specs/distribution/release-process.md § PR check: a change that alters the rendered scripts lands in a publication commit.",
                problems = problems.join("\n  - ")
            ));
        }
        println!("OK: release match (install.sh, install.ps1)");
        return Ok(());
    }

    // No script-ids.txt: fail only if any *.sig is present — signatures must
    // not be committed without the file that pairs them.
    let mut sigs: Vec<String> = Vec::new();
    if dir.is_dir() {
        let entries = fs::read_dir(dir).map_err(|e| format!("cannot read '{release_dir}': {e}"))?;
        for entry in entries {
            let entry = entry.map_err(|e| format!("cannot list '{release_dir}': {e}"))?;
            let name = entry.file_name().to_string_lossy().to_string();
            if name.ends_with(".sig") {
                sigs.push(name);
            }
        }
    }
    if !sigs.is_empty() {
        return Err(format!(
            "{release_dir} contains signature(s): {} — but no script-ids.txt. Signatures land together with script-ids.txt in a publication commit (specs/distribution/release-process.md § PR check).",
            sigs.join(", ")
        ));
    }
    println!("OK: release match (no script-ids.txt; no signatures committed)");
    Ok(())
}

// ---------------------------------------------------------------------------
// tests

#[cfg(test)]
mod tests {
    use super::*;

    /// Replace only the first occurrence of `from` in `haystack`.
    fn replacen(haystack: &str, from: &str, to: &str) -> String {
        let Some(idx) = haystack.find(from) else { return haystack.to_string() };
        let mut out = String::with_capacity(haystack.len());
        out.push_str(&haystack[..idx]);
        out.push_str(to);
        out.push_str(&haystack[idx + from.len()..]);
        out
    }

    fn row(id: &str, format: &str, path: &str, version: &str, url: &str) -> ModuleRowRaw {
        ModuleRowRaw {
            id: Some(id.to_string()),
            version: Some(version.to_string()),
            url: Some(url.to_string()),
            sha256: Some("a".repeat(64)),
            size: Some(serde_json::json!(1024)),
            format: Some(format.to_string()),
            path: Some(path.to_string()),
            license: None,
        }
    }

    fn row_json(row: &ModuleRowRaw) -> serde_json::Value {
        let mut obj = serde_json::Map::new();
        if let Some(s) = &row.id { obj.insert("id".into(), serde_json::json!(s)); }
        if let Some(s) = &row.version { obj.insert("version".into(), serde_json::json!(s)); }
        if let Some(s) = &row.url { obj.insert("url".into(), serde_json::json!(s)); }
        if let Some(s) = &row.sha256 { obj.insert("sha256".into(), serde_json::json!(s)); }
        if let Some(s) = &row.size { obj.insert("size".into(), s.clone()); }
        if let Some(s) = &row.format { obj.insert("format".into(), serde_json::json!(s)); }
        if let Some(s) = &row.path { obj.insert("path".into(), serde_json::json!(s)); }
        if let Some(s) = &row.license { obj.insert("license".into(), serde_json::json!(s)); }
        serde_json::Value::Object(obj)
    }

    fn table_rows(platforms: &[(&str, Vec<ModuleRowRaw>)]) -> String {
        let mut map = serde_json::Map::new();
        for (key, rows) in platforms {
            let arr: Vec<serde_json::Value> = rows.iter().map(row_json).collect();
            map.insert(key.to_string(), serde_json::Value::Array(arr));
        }
        serde_json::json!({ "platforms": map }).to_string()
    }

    fn core_rows() -> Vec<ModuleRowRaw> {
        vec![row("redvig", "tar.gz", "redvig", "0.1.0", "https://example.com/redvig-0.1.0-linux-x64.tar.gz")]
    }

    #[test]
    fn validate_table_accepts_all_five_platforms() {
        let rows: [(&str, Vec<ModuleRowRaw>); 5] = [
            ("linux-x64", core_rows()),
            ("linux-arm64", core_rows()),
            ("macos-arm64", core_rows()),
            ("windows-x64", vec![row("redvig", "zip", "redvig.exe", "0.1.0", "https://example.com/redvig-0.1.0-windows-x64.zip")]),
            ("windows-arm64", vec![row("redvig", "zip", "redvig.exe", "0.1.0", "https://example.com/redvig-0.1.0-windows-arm64.zip")]),
        ];
        let json = table_rows(&rows);
        let table = validate_table(&json).unwrap();
        assert_eq!(table.platforms.len(), 5);
    }

    #[test]
    fn validate_table_rejects_missing_and_unknown_platforms() {
        let mut rows: Vec<(&str, Vec<ModuleRowRaw>)> = Vec::new();
        for (key, v) in [("linux-x64", core_rows()), ("linux-arm64", core_rows()), ("macos-arm64", core_rows()), ("windows-x64", vec![row("redvig", "zip", "redvig.exe", "0.1.0", "https://example.com/x.zip")])] {
            rows.push((key, v));
        }
        let json = table_rows(&rows);
        let err = validate_table(&json).unwrap_err();
        assert!(err.contains("missing platforms: windows-arm64"), "{err}");

        let mut rows: Vec<(&str, Vec<ModuleRowRaw>)> = Vec::new();
        for (key, v) in [
            ("linux-x64", core_rows()), ("linux-arm64", core_rows()), ("macos-arm64", core_rows()),
            ("windows-x64", vec![row("redvig", "zip", "redvig.exe", "0.1.0", "https://example.com/x.zip")]),
            ("windows-arm64", vec![row("redvig", "zip", "redvig.exe", "0.1.0", "https://example.com/x.zip")]),
            ("plan9-x64", core_rows()),
        ] {
            rows.push((key, v));
        }
        let json = table_rows(&rows);
        let err = validate_table(&json).unwrap_err();
        assert!(err.contains("unsupported platforms in modules.json: plan9-x64"), "{err}");
    }

    #[test]
    fn validate_row_rejects_bad_id_and_bad_url() {
        let mut r = row("REDIVG", "tar.gz", "redvig", "0.1.0", "https://example.com/a.tar.gz");
        let err = validate_row("linux-x64", &r).unwrap_err();
        assert!(err.contains("bad id"), "{err}");

        r = row("redvig", "tar.gz", "redvig", "0.1.0", "http://example.com/a.tar.gz");
        let err = validate_row("linux-x64", &r).unwrap_err();
        assert!(err.contains("https"), "{err}");

        r = row("redvig", "tar.gz", "redvig", "0.1.0", "https://example.com/latest/download/a.tar.gz");
        let err = validate_row("linux-x64", &r).unwrap_err();
        assert!(err.contains("latest"), "{err}");
    }

    #[test]
    fn validate_row_rejects_zip_outside_windows_and_tar_gz_on_windows() {
        let r = row("redvig", "zip", "redvig", "0.1.0", "https://example.com/x.zip");
        let err = validate_row("linux-x64", &r).unwrap_err();
        assert!(err.contains("only for Windows"), "{err}");

        let r = row("redvig", "tar.gz", "redvig.exe", "0.1.0", "https://example.com/x.tar.gz");
        let err = validate_row("windows-x64", &r).unwrap_err();
        assert!(err.contains("only for POSIX"), "{err}");

        let r = row("redvig", "tar.xz", "redvig", "0.1.0", "https://example.com/x.tar.xz");
        let err = validate_row("linux-x64", &r).unwrap_err();
        assert!(err.contains("unknown archive format"), "{err}");
    }

    #[test]
    fn validate_row_rejects_absolute_and_dotdot_paths() {
        for bad in ["/abs/redvig", "\\abs\\redvig", "C:/abs/redvig.exe", "a/../b", "..", ""] {
            let r = row("redvig", "tar.gz", bad, "0.1.0", "https://example.com/x.tar.gz");
            let err = validate_row("linux-x64", &r).unwrap_err();
            assert!(err.contains("path"), "expected path rejection for '{bad}': {err}");
        }
    }

    #[test]
    fn validate_row_rejects_missing_or_non_integer_size() {
        let mut r = row("redvig", "tar.gz", "redvig", "0.1.0", "https://example.com/x.tar.gz");
        r.size = None;
        let err = validate_row("linux-x64", &r).unwrap_err();
        assert!(err.contains("missing 'size'"), "{err}");

        r.size = Some(serde_json::json!("large"));
        let err = validate_row("linux-x64", &r).unwrap_err();
        assert!(err.contains("integer number of bytes"), "{err}");

        r.size = Some(serde_json::json!(1.5));
        let err = validate_row("linux-x64", &r).unwrap_err();
        assert!(err.contains("integer number of bytes"), "{err}");
    }

    #[test]
    fn validate_table_requires_core_and_unique_ids() {
        let mut rows = vec![row("redvig", "tar.gz", "redvig", "0.1.0", "https://example.com/x.tar.gz")];
        assert!(validate_table(&table_rows(&[("linux-x64", rows.clone()), ("linux-arm64", core_rows()), ("macos-arm64", core_rows()), ("windows-x64", vec![row("redvig", "zip", "redvig.exe", "0.1.0", "https://example.com/x.zip")]), ("windows-arm64", vec![row("redvig", "zip", "redvig.exe", "0.1.0", "https://example.com/x.zip")])])).is_ok());

        // Remove the core from macos-arm64.
        rows = vec![row("jdk", "tar.gz", "jdk/java", "1.0", "https://example.com/jdk.tar.gz")];
        rows[0].license = Some("mcp-steroid".into());
        let err = validate_table(&table_rows(&[("linux-x64", core_rows()), ("linux-arm64", core_rows()), ("macos-arm64", rows), ("windows-x64", vec![row("redvig", "zip", "redvig.exe", "0.1.0", "https://example.com/x.zip")]), ("windows-arm64", vec![row("redvig", "zip", "redvig.exe", "0.1.0", "https://example.com/x.zip")])])).unwrap_err();
        assert!(err.contains("no 'redvig' core module"), "{err}");

        // Duplicate id.
        let dup = vec![
            row("redvig", "tar.gz", "redvig", "0.1.0", "https://example.com/a.tar.gz"),
            row("redvig", "tar.gz", "redvig", "0.1.0", "https://example.com/b.tar.gz"),
        ];
        let err = validate_table(&table_rows(&[("linux-x64", dup), ("linux-arm64", core_rows()), ("macos-arm64", core_rows()), ("windows-x64", vec![row("redvig", "zip", "redvig.exe", "0.1.0", "https://example.com/x.zip")]), ("windows-arm64", vec![row("redvig", "zip", "redvig.exe", "0.1.0", "https://example.com/x.zip")])])).unwrap_err();
        assert!(err.contains("listed twice"), "{err}");
    }

    #[test]
    fn validate_row_requires_license_for_third_party() {
        let r = row("jdk", "tar.gz", "jdk/java", "1.0", "https://example.com/jdk.tar.gz");
        let err = validate_row("linux-x64", &r).unwrap_err();
        assert!(err.contains("license id"), "{err}");

        let mut r = row("jdk", "tar.gz", "jdk/java", "1.0", "https://example.com/jdk.tar.gz");
        r.license = Some("mcp-steroid".into());
        assert!(validate_row("linux-x64", &r).is_ok());

        let mut ours = row("intellij", "tar.gz", "redvig/lib/redvig.jar", "1.0", "https://example.com/ide.tar.gz");
        assert!(validate_row("linux-x64", &ours).is_ok());
        ours.license = Some("mcp-steroid".into());
        assert!(validate_row("linux-x64", &ours).unwrap_err().contains("our own module"));
    }

    /// A representative template pair: the header and the handoff literal both
    /// carry the `@@SCRIPT_ID@@` placeholder, exactly like the real templates.
    fn template_pair() -> (&'static str, &'static str) {
        (
            "#!/bin/sh\n# redvig-release: script=install.sh script-id=@@SCRIPT_ID@@\n# redvig version: @@VERSION@@\nset -eu\nVERSION='@@VERSION@@'\nmain() {\n  case \"$key\" in\n@@PLATFORM_CASE_SH@@\n    *) fail 'no' ;;\n  esac\n  REDVIG_INSTALL_SCRIPT_ID='@@SCRIPT_ID@@' \"$core\" install redvig < /dev/null\n}\nmain \"$@\"\n",
            "# redvig-release: script=install.ps1 script-id=@@SCRIPT_ID@@\n# redvig version: @@VERSION@@\n$v = '@@VERSION@@'\n@@PLATFORM_TABLE_PS@@\n$mods = $Table[$platform]\n'REDVIG_INSTALL_SCRIPT_ID', '@@SCRIPT_ID@@'\n",
        )
    }

    fn render_two(version: &str, rows: &[(&str, Vec<ModuleRowRaw>)], template_sh: &str, template_ps: &str) -> (String, String) {
        let table = validate_table(&table_rows(rows)).unwrap();
        render_scripts(version, &table, template_sh, template_ps).unwrap()
    }

    #[test]
    fn render_produces_sh_and_ps_with_all_platforms_and_no_placeholder() {
        let (template_sh, template_ps) = template_pair();

        let rows: Vec<(&str, Vec<ModuleRowRaw>)> = vec![
            ("linux-x64", vec![row("redvig", "tar.gz", "redvig", "0.1.0", "https://example.com/a.tar.gz")]),
            ("linux-arm64", vec![row("redvig", "tar.gz", "redvig", "0.1.0", "https://example.com/b.tar.gz")]),
            ("macos-arm64", vec![row("redvig", "tar.gz", "redvig", "0.1.0", "https://example.com/c.tar.gz")]),
            ("windows-x64", vec![row("redvig", "zip", "redvig.exe", "0.1.0", "https://example.com/d.zip")]),
            ("windows-arm64", vec![row("redvig", "zip", "redvig.exe", "0.1.0", "https://example.com/e.zip")]),
        ];
        let (sh, ps) = render_two("0.1.0", &rows, template_sh, template_ps);

        assert!(sh.contains("# redvig-release: script=install.sh script-id="), "{sh}");
        assert!(sh.contains("# redvig version: 0.1.0"), "{sh}");
        let (script, id) = parse_header(&sh).unwrap();
        assert_eq!(script, "install.sh");
        assert_eq!(id.len(), 64);
        assert!(is_valid_installer_id(&id));
        assert!(sh.contains(&format!("REDVIG_INSTALL_SCRIPT_ID='{id}'")), "{sh}");
        assert!(recompute_script_id(&sh, &id) == id);
        // install.sh is LF and recomputes from its final bytes.
        assert!(!sh.contains('\r'), "{sh}");

        let (script, id) = parse_header(&ps).unwrap();
        assert_eq!(script, "install.ps1");
        assert!(ps.contains(&format!("'REDVIG_INSTALL_SCRIPT_ID', '{id}'")), "{ps}");
        assert!(recompute_script_id(&ps, &id) == id);
        // install.ps1 is CRLF: no bare LF anywhere.
        assert!(ps.contains("\r\n"), "{ps}");
        assert!(ps.replace("\r\n", "").find('\n').is_none(), "{ps}");

        for key in WINDOWS_PLATFORMS {
            assert!(ps.contains(&format!("'{}'", key)), "{ps}");
            assert!(!sh.contains(key), "sh must not carry Windows arms {key}");
        }
        for key in POSIX_PLATFORMS {
            assert!(sh.contains(&format!("{key})")), "{sh}");
            assert!(!ps.contains(&format!("'{key}'")), "ps must not carry POSIX arms {key}");
        }
        assert!(!sh.contains("@@"), "{sh}");
        assert!(!ps.contains("@@"), "{ps}");
    }

    #[test]
    fn render_rejects_non_ascii_values() {
        let (template_sh, template_ps) = template_pair();

        let mut r = row("redvig", "tar.gz", "redvig", "0.1.0", "https://example.com/x.tar.gz");
        r.url = Some("https://example.com/\u{2603}.tar.gz".into()); // non-ASCII (snowman)
        let rows: Vec<(&str, Vec<ModuleRowRaw>)> = vec![
            ("linux-x64", vec![r.clone()]),
            ("linux-arm64", core_rows()),
            ("macos-arm64", core_rows()),
            ("windows-x64", vec![row("redvig", "zip", "redvig.exe", "0.1.0", "https://example.com/x.zip")]),
            ("windows-arm64", vec![row("redvig", "zip", "redvig.exe", "0.1.0", "https://example.com/x.zip")]),
        ];
        let table = validate_table(&table_rows(&rows)).unwrap();
        let err = render_scripts("0.1.0", &table, template_sh, template_ps).unwrap_err();
        assert!(err.contains("ASCII"), "{err}");
    }

    #[test]
    fn render_escapes_shell_and_powershell_values() {
        let (template_sh, template_ps) = template_pair();

        let nasty_url = "https://example.com/a'b c$`d/x.tar.gz";
        let r = row("redvig", "tar.gz", "re'd vig/x", "0.1.0", nasty_url);
        let rwin = row("redvig", "zip", "re'd vig\\x.exe", "0.1.0", "https://example.com/a'b c$`d/x.zip");
        let rows: Vec<(&str, Vec<ModuleRowRaw>)> = vec![
            ("linux-x64", vec![r.clone()]),
            ("linux-arm64", core_rows()),
            ("macos-arm64", core_rows()),
            ("windows-x64", vec![rwin.clone()]),
            ("windows-arm64", vec![row("redvig", "zip", "redvig.exe", "0.1.0", "https://example.com/x.zip")]),
        ];
        let table = validate_table(&table_rows(&rows)).unwrap();
        let (sh, ps) = render_scripts("0.1.0", &table, template_sh, template_ps).unwrap();

        // Shell: the quote is escaped so the single-quoted literal survives.
        assert!(sh.contains("mod_1_path='re'\\''d vig/x'"), "{sh}");
        assert!(sh.contains("mod_1_url='https://example.com/a'\\''b c$`d/x.tar.gz'"), "{sh}");
        // PowerShell: the quote is doubled inside the single-quoted literal.
        assert!(ps.contains("'re''d vig\\x.exe'"), "{ps}");
        assert!(ps.contains("'https://example.com/a''b c$`d/x.zip'"), "{ps}");
    }

    #[test]
    fn to_crlf_normalizes_line_endings() {
        assert_eq!(to_crlf("a\nb\n"), "a\r\nb\r\n");
        assert_eq!(to_crlf("a\r\nb\r\n"), "a\r\nb\r\n");
        assert_eq!(to_crlf("a\nb"), "a\r\nb");
        assert_eq!(to_crlf("\r\n"), "\r\n");
    }

    #[test]
    fn to_lf_normalizes_line_endings() {
        assert_eq!(to_lf_normal("a\r\nb\r\n"), "a\nb\n");
        assert_eq!(to_lf_normal("a\nb\n"), "a\nb\n");
        assert_eq!(to_lf_normal("a\rb\n"), "a\nb\n");
        assert_eq!(to_lf_normal("\r\n"), "\n");
        assert_eq!(to_lf_normal("\r"), "\n");
    }

    #[test]
    fn crlf_template_renders_identical_sh_bytes() {
        let (template_sh, template_ps) = template_pair();
        let crlf_sh = template_sh.replace('\n', "\r\n");
        let crlf_ps = template_ps.replace('\n', "\r\n");
        let rows: Vec<(&str, Vec<ModuleRowRaw>)> = vec![
            ("linux-x64", vec![row("redvig", "tar.gz", "redvig", "0.1.0", "https://example.com/a.tar.gz")]),
            ("linux-arm64", vec![row("redvig", "tar.gz", "redvig", "0.1.0", "https://example.com/b.tar.gz")]),
            ("macos-arm64", vec![row("redvig", "tar.gz", "redvig", "0.1.0", "https://example.com/c.tar.gz")]),
            ("windows-x64", vec![row("redvig", "zip", "redvig.exe", "0.1.0", "https://example.com/d.zip")]),
            ("windows-arm64", vec![row("redvig", "zip", "redvig.exe", "0.1.0", "https://example.com/e.zip")]),
        ];
        // The same template should render identical bytes whether it is LF or CRLF.
        let (sh_lf, ps_lf) = render_two("0.1.0", &rows, template_sh, template_ps);
        let (sh_crlf, ps_crlf) = render_two("0.1.0", &rows, &crlf_sh, &crlf_ps);
        assert_eq!(sh_lf, sh_crlf, "LF and CRLF templates must render identical install.sh bytes");
        assert_eq!(ps_lf, ps_crlf, "LF and CRLF templates must render identical install.ps1 bytes");
    }

    #[test]
    fn placeholder_scan_finds_stray_placeholders() {
        assert_eq!(regex_placeholder_beyond_script_id("intact"), None);
        assert_eq!(regex_placeholder_beyond_script_id("@@LEFTOVER@@").as_deref(), Some("@@LEFTOVER@@"));
        assert_eq!(regex_placeholder_beyond_script_id("a@@B@@b").as_deref(), Some("@@B@@"));
        assert_eq!(regex_placeholder_beyond_script_id("@@has-dashes@@"), None);
        assert_eq!(regex_placeholder_beyond_script_id("@@SCRIPT_ID@@"), None);
        assert_eq!(regex_placeholder_beyond_script_id("@@SCRIPT_ID@@ @@STRAGER@@").as_deref(), Some("@@STRAGER@@"));
    }

    #[test]
    fn effective_version_charset_is_accepted() {
    assert!(is_valid_effective_version("0-dev"));
    assert!(is_valid_effective_version("0.42.1-gabcdef123456"));
    assert!(is_valid_effective_version("0.1.0"));
    assert!(is_valid_effective_version("1.42.1-gabcdef123456"));
    assert!(is_valid_effective_version("1.42.1-gabcdef123456.789"));
    assert!(!is_valid_effective_version(""));
    assert!(!is_valid_effective_version("0-dev "));
    assert!(!is_valid_effective_version("0/dev"));
    assert!(!is_valid_effective_version("0.1.0/1"));
    assert!(!is_valid_effective_version("0 dev"));
    assert!(!is_valid_effective_version("0\u{2603}" as &str));
    assert!(!is_valid_effective_version(&"a".repeat(129)));
    }

    #[test]
    fn sha256_hex_matches_known_vectors() {
    assert_eq!(sha256_hex(b""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
    assert_eq!(sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    assert_eq!(
        sha256_hex(b"The quick brown fox jumps over the lazy dog"),
        "d7a8fbb307d7809469ca9abcb0082e4f8d5651e46d3cdb762d02d0bf37c9e592"
    );
    }

    #[test]
    fn script_id_embedded_in_both_places_recomputes() {
    let (template_sh, template_ps) = template_pair();
    let rows: Vec<(&str, Vec<ModuleRowRaw>)> = vec![
        ("linux-x64", vec![row("redvig", "tar.gz", "redvig", "0.1.0", "https://example.com/a.tar.gz")]),
        ("linux-arm64", vec![row("redvig", "tar.gz", "redvig", "0.1.0", "https://example.com/b.tar.gz")]),
        ("macos-arm64", vec![row("redvig", "tar.gz", "redvig", "0.1.0", "https://example.com/c.tar.gz")]),
        ("windows-x64", vec![row("redvig", "zip", "redvig.exe", "0.1.0", "https://example.com/d.zip")]),
        ("windows-arm64", vec![row("redvig", "zip", "redvig.exe", "0.1.0", "https://example.com/e.zip")]),
    ];
    let (sh, ps) = render_two("0.1.0", &rows, template_sh, template_ps);
    for (script, text) in [("install.sh", &sh), ("install.ps1", &ps)] {
        let id = verify_script(script, text).unwrap();
        // Recompute agrees by construction: replace the digest with zeros, hash.
        assert_eq!(recompute_script_id(text, &id), id);
        // Both places carry the digest — the same one the header declares.
        assert_eq!(text.matches(&id).count(), 2, "{script} must carry the ID exactly twice: {text}");
    }
    }

    #[test]
    fn script_id_verification_requires_exact_count_and_handoff_form() {
    let (template_sh, template_ps) = template_pair();
    let rows: Vec<(&str, Vec<ModuleRowRaw>)> = vec![
        ("linux-x64", vec![row("redvig", "tar.gz", "redvig", "0.1.0", "https://example.com/a.tar.gz")]),
        ("linux-arm64", vec![row("redvig", "tar.gz", "redvig", "0.1.0", "https://example.com/b.tar.gz")]),
        ("macos-arm64", vec![row("redvig", "tar.gz", "redvig", "0.1.0", "https://example.com/c.tar.gz")]),
        ("windows-x64", vec![row("redvig", "zip", "redvig.exe", "0.1.0", "https://example.com/d.zip")]),
        ("windows-arm64", vec![row("redvig", "zip", "redvig.exe", "0.1.0", "https://example.com/e.zip")]),
    ];
    let (sh, ps) = render_two("0.1.0", &rows, template_sh, template_ps);

    for (script, text) in [("install.sh", &sh), ("install.ps1", &ps)] {
        // valid: the ID occurs exactly twice, once in the header and once in
        // the canonical handoff form, and recomputes from the bytes.
        let id = verify_script(script, text).unwrap();
        assert!(is_valid_installer_id(&id));
        assert_eq!(text.matches(&id).count(), 2, "{script}: {text}");
        assert_eq!(recompute_script_id(text, &id), id);

        // a third occurrence in a comment (specs/distribution/signing.md).
        let comment = match script {
            "install.sh" => format!("{text}# a stray mention: {id}\n"),
            _ => format!("{text}# a stray mention: {id}\r\n"),
        };
        let err = verify_script(script, &comment).unwrap_err();
        assert!(err.contains("occurs 3 times"), "{script}: {err}");

        // missing handoff: every line carrying the handoff literal is removed.
        let missing = text
            .lines()
            .filter(|line| !line.contains("REDVIG_INSTALL_SCRIPT_ID"))
            .collect::<Vec<_>>()
            .join(if script == "install.sh" { "\n" } else { "\r\n" });
        let err = verify_script(script, &missing).unwrap_err();
        assert!(err.contains("handoff"), "{script}: {err}");

        // handoff ID differs from the header's.
        let other = "b".repeat(64);
        let mismatch = match script {
            "install.sh" => text.replace(
                &format!("REDVIG_INSTALL_SCRIPT_ID='{id}'"),
                &format!("REDVIG_INSTALL_SCRIPT_ID='{other}'"),
            ),
            _ => text.replace(
                &format!("'REDVIG_INSTALL_SCRIPT_ID', '{id}'"),
                &format!("'REDVIG_INSTALL_SCRIPT_ID', '{other}'"),
            ),
        };
        assert!(mismatch.contains(&other), "{script}: the handoff literal must be rewritten");
        let err = verify_script(script, &mismatch).unwrap_err();
        assert!(err.contains("differs"), "{script}: {err}");
    }
    }

    #[test]
    fn script_id_verification_rejects_wrong_bytes_and_names() {
    let (template_sh, _template_ps) = template_pair();
    let rows: Vec<(&str, Vec<ModuleRowRaw>)> = vec![
        ("linux-x64", vec![row("redvig", "tar.gz", "redvig", "0.1.0", "https://example.com/a.tar.gz")]),
        ("linux-arm64", vec![row("redvig", "tar.gz", "redvig", "0.1.0", "https://example.com/b.tar.gz")]),
        ("macos-arm64", vec![row("redvig", "tar.gz", "redvig", "0.1.0", "https://example.com/c.tar.gz")]),
        ("windows-x64", vec![row("redvig", "zip", "redvig.exe", "0.1.0", "https://example.com/d.zip")]),
        ("windows-arm64", vec![row("redvig", "zip", "redvig.exe", "0.1.0", "https://example.com/e.zip")]),
    ];
    let table = validate_table(&table_rows(&rows)).unwrap();
    let (sh, _ps) = render_scripts("0.1.0", &table, template_sh, &template_pair().1).unwrap();

    // A script whose header declares a wrong ID.
    let wrong = sh.replacen(&id_from(&sh), &"0".repeat(64).to_string(), 1);
    let (script, wrong_id) = parse_header(&wrong).unwrap();
    assert_eq!(script, "install.sh");
    assert_ne!(recompute_script_id(&wrong, &wrong_id), wrong_id);
    assert!(verify_script("install.sh", &wrong).is_err());

    // A script with no header line at all.
    let no_header = "#!/bin/sh\nset -eu\n";
    assert!(verify_script("install.sh", no_header).unwrap_err().contains("missing header"));

    // A mismatched filename: the header names install.ps1 but the file is install.sh.
    let tampered = sh.replace("script=install.sh", "script=install.ps1");
    assert!(verify_script("install.sh", &tampered).unwrap_err().contains("install.ps1"));

    // Wrong digest in the header (recompute disagrees).
    let garbage = replacen(&sh, &id_from(&sh), &"deadbeef".repeat(8));
    assert!(verify_script("install.sh", &garbage).is_err());
    }

    #[test]
    fn release_match_mode_checks_ids_and_signatures() {
    // Build the fixture dir with the committed rendered scripts.
    let tmp = tempfile_scratch("release-match");
    let dir = tmp.join("release");
    std::fs::create_dir_all(&dir).unwrap();

    let (template_sh, template_ps) = template_pair();
    let rows: Vec<(&str, Vec<ModuleRowRaw>)> = vec![
        ("linux-x64", vec![row("redvig", "tar.gz", "redvig", "0.1.0", "https://example.com/a.tar.gz")]),
        ("linux-arm64", vec![row("redvig", "tar.gz", "redvig", "0.1.0", "https://example.com/b.tar.gz")]),
        ("macos-arm64", vec![row("redvig", "tar.gz", "redvig", "0.1.0", "https://example.com/c.tar.gz")]),
        ("windows-x64", vec![row("redvig", "zip", "redvig.exe", "0.1.0", "https://example.com/d.zip")]),
        ("windows-arm64", vec![row("redvig", "zip", "redvig.exe", "0.1.0", "https://example.com/e.zip")]),
    ];
    let table = validate_table(&table_rows(&rows)).unwrap();
    let (sh, ps) = render_scripts("0.1.0", &table, template_sh, template_ps).unwrap();
    let sh_path = tmp.join("install.sh");
    let ps_path = tmp.join("install.ps1");
    std::fs::write(&sh_path, &sh).unwrap();
    std::fs::write(&ps_path, &ps).unwrap();

    let mut flags = BTreeMap::new();
    flags.insert("sh".to_string(), vec![sh_path.to_string_lossy().to_string()]);
    flags.insert("ps".to_string(), vec![ps_path.to_string_lossy().to_string()]);
    flags.insert("release-dir".to_string(), vec![dir.to_string_lossy().to_string()]);

    // No script-ids.txt: the scripts match an empty release dir.
    release_match_mode(flags.clone()).unwrap();

    // A committed .sig without script-ids.txt must fail.
    std::fs::write(dir.join("install.sh.sig"), "fake-sig").unwrap();
    let err = release_match_mode(flags.clone()).unwrap_err();
    assert!(err.contains(".sig"), "{err}");
    assert!(err.contains("release-process"), "{err}");
    std::fs::remove_file(dir.join("install.sh.sig")).unwrap();

    // A release without its script IDs is not the state before the first release.
    std::fs::write(dir.join("version.txt"), "0.1.0\n").unwrap();
    let err = release_match_mode(flags.clone()).unwrap_err();
    assert!(err.contains("script-ids.txt"), "{err}");

    // script-ids.txt with matching IDs passes only with both signatures.
    let (_, sh_id) = parse_header(&sh).unwrap();
    let (_, ps_id) = parse_header(&ps).unwrap();
    std::fs::write(
        dir.join("script-ids.txt"),
        format!("install.sh {sh_id}\ninstall.ps1 {ps_id}\n"),
    )
    .unwrap();
    let err = release_match_mode(flags.clone()).unwrap_err();
    assert!(err.contains("install.sh.sig") && err.contains("install.ps1.sig"), "{err}");
    std::fs::write(dir.join("install.sh.sig"), "fake-sig").unwrap();
    let err = release_match_mode(flags.clone()).unwrap_err();
    assert!(!err.contains("install.sh.sig") && err.contains("install.ps1.sig"), "{err}");
    std::fs::write(dir.join("install.ps1.sig"), "fake-sig").unwrap();
    release_match_mode(flags.clone()).unwrap();

    // A mismatch is rejected with a pointer to the PR check.
    std::fs::write(
        dir.join("script-ids.txt"),
        format!("install.sh {}\ninstall.ps1 {ps_id}\n", "0".repeat(64)),
    )
    .unwrap();
    let err = release_match_mode(flags.clone()).unwrap_err();
    assert!(err.contains("install.sh"), "{err}");
    assert!(err.contains("release-process"), "{err}");

    // A missing line is rejected.
    std::fs::write(dir.join("script-ids.txt"), format!("install.sh {sh_id}\n")).unwrap();
    let err = release_match_mode(flags.clone()).unwrap_err();
    assert!(err.contains("install.ps1"), "{err}");

    let _ = std::fs::remove_dir_all(&tmp);
    }

    fn temp_file_for(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("installgen-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
    }

    fn id_from(script: &str) -> String {
    parse_header(script).unwrap().1
    }

  
    fn tempfile_scratch(tag: &str) -> PathBuf {
        temp_file_for(tag)
    }

}

#[cfg(test)]
mod committed_fixture_tests {
    //! Drive validate_mode against the committed fixtures and the committed
    //! manifest (specs/distribution/test-strategy.md, Layer 1: "the
    //! fixture archives and the modules.json manifest committed under
    //! cli/installgen/testdata/").
    //!
    //! Bazel resolves the files through the runfiles tree (bare relative
    //! paths, POSIX hosts only); plain cargo reads them via CARGO_MANIFEST_DIR.
    //! These lanes need the host's tar/unzip, so they are POSIX-only.

    use super::*;
    use std::fs;
    use std::path::{Path, PathBuf};

    fn fixture_files() -> Vec<PathBuf> {
        if let Ok(raw) = std::env::var("INSTALLGEN_TEST_FIXTURE_FILES") {
            if !raw.trim().is_empty() {
                let repo = option_env!("REPOSITORY_NAME").expect("REPOSITORY_NAME is not set: only Bazel sets this");
                let r = runfiles::Runfiles::create().expect("failed to locate Bazel runfiles");
                let files: Vec<PathBuf> = raw
                    .split(' ')
                    .filter(|s| !s.trim().is_empty())
                    .map(|p| r.rlocation_from(p, repo).unwrap_or_else(|| panic!("failed to locate {p} in runfiles")))
                    .collect();
                return files;
            }
        }
        let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let mut files = vec![manifest.join("testdata/modules.json")];
        for entry in fs::read_dir(manifest.join("testdata/fixtures")).unwrap() {
            files.push(entry.unwrap().path());
        }
        files
    }

    fn licenses_dir() -> PathBuf {
        if let Ok(raw) = std::env::var("INSTALLGEN_TEST_LICENSE_FILES") {
            if !raw.trim().is_empty() {
                let repo = option_env!("REPOSITORY_NAME").expect("REPOSITORY_NAME is not set: only Bazel sets this");
                let r = runfiles::Runfiles::create().expect("failed to locate Bazel runfiles");
                let files: Vec<PathBuf> = raw
                    .split(' ')
                    .filter(|s| !s.trim().is_empty())
                    .map(|p| r.rlocation_from(p, repo).unwrap_or_else(|| panic!("failed to locate {p} in runfiles")))
                    .collect();
                if let Some(first) = files.first() {
                    if let Some(dir) = first.parent() {
                        return dir.to_path_buf();
                    }
                }
            }
        }
        let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        manifest.join("../../licenses")
    }

    fn committed_testdata() -> (PathBuf, PathBuf, PathBuf) {
        let files = fixture_files();
        let mut modules = None;
        let mut fixtures = None;
        for f in &files {
            if f.file_name().map(|n| n == "modules.json").unwrap_or(false) {
                modules = Some(f.clone());
            } else {
                fixtures = Some(f.parent().unwrap().to_path_buf());
            }
        }
        (
            modules.expect("no modules.json among the committed fixture files"),
            fixtures.expect("no fixture archives among the committed fixture files"),
            licenses_dir(),
        )
    }

    fn flags(modules: &Path, archives_dir: &Path, licenses_dir: &Path) -> BTreeMap<String, Vec<String>> {
        let mut f = BTreeMap::new();
        f.insert("modules".to_string(), vec![modules.to_string_lossy().to_string()]);
        f.insert("archives-dir".to_string(), vec![archives_dir.to_string_lossy().to_string()]);
        f.insert("licenses-dir".to_string(), vec![licenses_dir.to_string_lossy().to_string()]);
        f
    }

    /// Remove its own directory when dropped so failures don't leak temp files.
    struct TempDir {
        path: PathBuf,
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn temp_manifest(original: &Path, tag: &str, edit: impl FnOnce(&mut serde_json::Value)) -> (TempDir, PathBuf) {
        let text = fs::read_to_string(original).unwrap();
        let mut json: serde_json::Value = serde_json::from_str(&text).unwrap();
        edit(&mut json);
        let dir = std::env::temp_dir().join(format!("installgen-test-{}-{tag}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("modules.json");
        fs::write(&path, serde_json::to_string_pretty(&json).unwrap()).unwrap();
        (TempDir { path: dir }, path)
    }

    #[test]
    fn committed_fixtures_validate_ok() {
        if cfg!(windows) {
            return; // POSIX lanes only (needs host tar/unzip)
        }
        let (modules, fixtures, licenses) = committed_testdata();
        let f = flags(&modules, &fixtures, &licenses);
        validate_mode(f).unwrap();
    }

    #[test]
    fn validate_mode_rejects_wrong_size() {
        if cfg!(windows) { return; }
        let (modules, fixtures, licenses) = committed_testdata();
        let (_guard, temp) = temp_manifest(&modules, "wrong-size", |json| {
            let row = json["platforms"]["linux-x64"]
                .as_array_mut().unwrap().iter_mut()
                .find(|r| r["id"] == "redvig").unwrap();
            row["size"] = serde_json::json!(row["size"].as_u64().unwrap() + 1);
        });
        let err = validate_mode(flags(&temp, &fixtures, &licenses)).unwrap_err();
        assert!(err.contains("size mismatch"), "{err}");
    }

    #[test]
    fn validate_mode_rejects_wrong_sha256() {
        if cfg!(windows) { return; }
        let (modules, fixtures, licenses) = committed_testdata();
        let (_guard, temp) = temp_manifest(&modules, "wrong-sha256", |json| {
            let row = json["platforms"]["linux-x64"]
                .as_array_mut().unwrap().iter_mut()
                .find(|r| r["id"] == "redvig").unwrap();
            row["sha256"] = serde_json::json!("0".repeat(64));
        });
        let err = validate_mode(flags(&temp, &fixtures, &licenses)).unwrap_err();
        assert!(err.contains("SHA-256 mismatch"), "{err}");
    }

    #[test]
    fn validate_mode_rejects_missing_path() {
        if cfg!(windows) { return; }
        let (modules, fixtures, licenses) = committed_testdata();
        let (_guard, temp) = temp_manifest(&modules, "missing-path", |json| {
            let row = json["platforms"]["linux-x64"]
                .as_array_mut().unwrap().iter_mut()
                .find(|r| r["id"] == "redvig").unwrap();
            row["path"] = serde_json::json!("no/such/file");
        });
        let err = validate_mode(flags(&temp, &fixtures, &licenses)).unwrap_err();
        assert!(err.contains("not found in"), "{err}");
    }

    #[test]
    fn validate_mode_rejects_license_id_with_no_file() {
        if cfg!(windows) { return; }
        let (modules, fixtures, licenses) = committed_testdata();
        let (_guard, temp) = temp_manifest(&modules, "bad-license", |json| {
            let rows = json["platforms"]["linux-x64"].as_array_mut().unwrap();
            let row = rows.iter_mut().find(|r| r["id"] == "jdk").unwrap();
            row["license"] = serde_json::json!("no-such-license");
        });
        let err = validate_mode(flags(&temp, &fixtures, &licenses)).unwrap_err();
        assert!(err.contains("no-such-license"), "{err}");
        assert!(err.contains("has no file"), "{err}");
    }

}
