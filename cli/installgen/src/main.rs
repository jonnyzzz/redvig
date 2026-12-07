//! installgen - the generator for the redvig install scripts.
//!
//! Two modes, per specs/distribution/install-scripts.md:
//! - `render` - pure: templates + VERSION + the module table (dist/install/modules.json)
//!   -> install.sh + install.ps1. No network, no disk access beyond the declared inputs.
//! - `validate` - release-time: given the archives (local files), checks size, SHA-256,
//!   path existence, and the module license id. Not needed in default runs.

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

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let Some(subcommand) = args.get(1) else {
        eprintln!("usage: installgen <render|validate> [--flags]");
        eprintln!("  render:  (--version <v> | --version-file <f>) --modules <modules.json> --template-sh <f> --template-ps <f> --out-sh <f> --out-ps <f>");
        eprintln!("  validate: --modules <modules.json> --archives-dir <dir> --licenses-dir <dir>");
        return ExitCode::from(2);
    };
    let result = match subcommand.as_str() {
        "render" => parse_flags(&args[2..]).and_then(render_mode),
        "validate" => parse_flags(&args[2..]).and_then(validate_mode),
        _ => Err(format!("unknown subcommand '{subcommand}' (expected render or validate)")),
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

/// A strict release version: MAJOR.MINOR.PATCH, decimal, no leading zeros
/// (`1.4.0` is valid; `01.4.0` is not), exactly the form the VERSION file and
/// the headers of the rendered scripts carry.
fn is_strict_release_version(v: &str) -> bool {
    fn valid_component(part: &str) -> bool {
        !part.is_empty()
            && part.chars().all(|c| c.is_ascii_digit())
            && (part.len() == 1 || !part.starts_with('0'))
    }
    let parts: Vec<&str> = v.split('.').collect();
    parts.len() == 3 && parts.iter().all(|p| valid_component(p))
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
            if id == "redvig" && !l.is_empty() {
                return Err(format!("{platform}/{id}: the core module has no third-party license (got '{l}')"));
            }
            Some(l)
        }
        None => {
            if id != "redvig" {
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
    if let Some(leftover) = regex_placeholder(&out) {
        return Err(format!("unresolved placeholder {leftover} in {name}"));
    }
    for (i, ch) in out.char_indices() {
        if !ch.is_ascii() {
            return Err(format!("{name} must be ASCII-only; first non-ASCII character at index {i}: U+{:04X}", ch as u32));
        }
    }
    Ok(out)
}

fn regex_placeholder(text: &str) -> Option<String> {
    // Cheap scan for an unresolved @@...@@ placeholder instead of pulling in a regex crate.
    let bytes = text.as_bytes();
    let mut i = 0;
    while i + 2 < bytes.len() {
        if bytes[i] == b'@' && bytes[i + 1] == b'@' {
            let rest = &text[i + 2..];
            if let Some(end) = rest.find("@@") {
                let inner = &rest[..end];
                if !inner.is_empty() && inner.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                    return Some(format!("@@{inner}@@"));
                }
            }
        }
        i += 1;
    }
    None
}

fn render_scripts(
    version: &str,
    table: &ValidTable,
    template_sh: &str,
    template_ps: &str,
) -> Result<(String, String), String> {
    let sh = render_script(
        template_sh,
        &[
            ("VERSION", version),
            ("PLATFORM_CASE_SH", &render_platform_case_sh(table)),
        ],
        "install.sh",
    )?;
    let ps = render_script(
        template_ps,
        &[
            ("VERSION", version),
            ("PLATFORM_TABLE_PS", &render_platform_table_ps(table)),
        ],
        "install.ps1",
    )?;
    Ok((sh, ps))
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
    if !is_strict_release_version(&version) {
        return Err(format!(
            "the version '{version}' must be MAJOR.MINOR.PATCH (decimal, no leading zeros)"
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

    let (sh, ps) = render_scripts(&version, &table, &template_sh, &template_ps)?;

    // The rendered .ps1 is a Windows launcher-ish file: .gitattributes pins
    // `*.ps1` to `text eol=crlf`, so the rendered bytes must be CRLF too —
    // otherwise the committed golden (checked out as CRLF on every platform)
    // differs from the render byte for byte. The POSIX script stays LF like
    // the rest of the repository.
    let ps = to_crlf(&ps);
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
            if row.id != "redvig" {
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
// tests

#[cfg(test)]
mod tests {
    use super::*;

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
    }

    #[test]
    fn render_produces_sh_and_ps_with_all_platforms_and_no_placeholder() {
        let template_sh = "#!/bin/sh\n# redvig-release: version=@@VERSION@@ script=install.sh\nset -eu\nVERSION='@@VERSION@@'\nmain() {\n  case \"$key\" in\n@@PLATFORM_CASE_SH@@\n    *) fail 'no' ;;\n  esac\n}\nmain \"$@\"\n";
        let template_ps = "# redvig-release: version=@@VERSION@@ script=install.ps1\n$v = '@@VERSION@@'\n@@PLATFORM_TABLE_PS@@\n$mods = $Table[$key]\n";

        let rows: Vec<(&str, Vec<ModuleRowRaw>)> = vec![
            ("linux-x64", vec![row("redvig", "tar.gz", "redvig", "0.1.0", "https://example.com/a.tar.gz")]),
            ("linux-arm64", vec![row("redvig", "tar.gz", "redvig", "0.1.0", "https://example.com/b.tar.gz")]),
            ("macos-arm64", vec![row("redvig", "tar.gz", "redvig", "0.1.0", "https://example.com/c.tar.gz")]),
            ("windows-x64", vec![row("redvig", "zip", "redvig.exe", "0.1.0", "https://example.com/d.zip")]),
            ("windows-arm64", vec![row("redvig", "zip", "redvig.exe", "0.1.0", "https://example.com/e.zip")]),
        ];
        let table = validate_table(&table_rows(&rows)).unwrap();
        let (sh, ps) = render_scripts("0.1.0", &table, template_sh, template_ps).unwrap();

        assert!(sh.contains("# redvig-release: version=0.1.0 script=install.sh"), "{sh}");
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
        let template_sh = "# redvig-release: version=@@VERSION@@ script=install.sh\nset -eu\nVERSION='@@VERSION@@'\n@@PLATFORM_CASE_SH@@\n";
        let template_ps = "# redvig-release: version=@@VERSION@@ script=install.ps1\n$v = '@@VERSION@@'\n@@PLATFORM_TABLE_PS@@\n";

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
        let template_sh = "# redvig-release: version=@@VERSION@@ script=install.sh\n# v = '@@VERSION@@'\n@@PLATFORM_CASE_SH@@\n";
        let template_ps = "# redvig-release: version=@@VERSION@@ script=install.ps1\n# v = '@@VERSION@@'\n@@PLATFORM_TABLE_PS@@\n";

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
    fn placeholder_scan_finds_stray_placeholders() {
        assert_eq!(regex_placeholder("intact"), None);
        assert_eq!(regex_placeholder("@@LEFTOVER@@").as_deref(), Some("@@LEFTOVER@@"));
        assert_eq!(regex_placeholder("a@@B@@b").as_deref(), Some("@@B@@"));
        assert_eq!(regex_placeholder("@@has-dashes@@"), None);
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

    #[test]
    fn strict_release_version_validation() {
        assert!(is_strict_release_version("0.1.0"));
        assert!(is_strict_release_version("1.10.20"));
        assert!(!is_strict_release_version("01.4.0"));
        assert!(!is_strict_release_version("1.4"));
        assert!(!is_strict_release_version("1.4.0.0"));
        assert!(!is_strict_release_version(""));
        assert!(!is_strict_release_version("1.x.0"));
        assert!(!is_strict_release_version("1.02.0"));
    }
}
