//! The identity of an install script (specs/distribution/signing.md): which
//! file it is, and the SHA-256 embedded in its header and its handoff line.

use std::path::Path;

use sha2::{Digest, Sha256};

use crate::launcher::is_valid_installer_id;
use crate::sshsig::{self, PublicKey};

/// The largest install script the updater accepts.
pub const MAX_SCRIPT: usize = 1024 * 1024;

/// The script this platform's updater downloads and runs.
pub const SCRIPT_NAME: &str = if cfg!(windows) { "install.ps1" } else { "install.sh" };

/// The release keys (specs/distribution/signing.md § Keys), compiled in.
const ALLOWED_SIGNERS: &str = include_str!("../../../distribution/allowed_signers");

pub fn built_in_keys() -> Result<Vec<PublicKey>, String> {
    sshsig::parse_allowed_signers(ALLOWED_SIGNERS)
}

/// All the checks, in order: the signature first, and only then the content.
/// Returns the script ID.
pub fn verify(name: &str, script: &[u8], signature: &[u8], keys: &[PublicKey]) -> Result<String, String> {
    if script.len() > MAX_SCRIPT {
        return Err("the script is over 1 MiB".into());
    }
    sshsig::verify(script, signature, sshsig::NAMESPACE, keys)?;
    script_id(name, script)
}

/// Reads `<file>` and `<file>.sig` and runs [`verify`] on them.
pub fn verify_file(file: &Path, keys: &[PublicKey]) -> Result<(String, Vec<u8>), String> {
    let name = file.file_name().and_then(|n| n.to_str()).ok_or("bad script file name")?;
    let mut sig_path = file.as_os_str().to_owned();
    sig_path.push(".sig");
    let script = read_limited(file, MAX_SCRIPT)?;
    let signature = read_limited(Path::new(&sig_path), sshsig::MAX_SIGNATURE)?;
    let id = verify(name, &script, &signature, keys)?;
    Ok((id, script))
}

/// Reads at most `max` bytes; a longer file is an error, not a truncation.
fn read_limited(path: &Path, max: usize) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let fail = |e: std::io::Error| format!("cannot read {}: {e}", path.display());
    let mut out = Vec::new();
    std::fs::File::open(path).map_err(fail)?.take(max as u64 + 1).read_to_end(&mut out).map_err(fail)?;
    if out.len() > max {
        return Err(format!("{} is too large", path.display()));
    }
    Ok(out)
}

fn script_id(name: &str, script: &[u8]) -> Result<String, String> {
    let text = std::str::from_utf8(script).map_err(|_| "the script is not text")?;
    let (line, before, after) = match name {
        "install.sh" => (1, "REDVIG_INSTALL_SCRIPT_ID='", "'"),
        "install.ps1" => (0, "'REDVIG_INSTALL_SCRIPT_ID', '", "'"),
        _ => return Err(format!("not an install script name: {name}")),
    };
    let id = text
        .lines()
        .nth(line)
        .and_then(|l| l.strip_prefix(&format!("# redvig-release: script={name} script-id=")))
        .filter(|id| is_valid_installer_id(id))
        .ok_or_else(|| format!("no valid {name} header"))?;
    if text.matches(id).count() != 2 || !text.contains(&format!("{before}{id}{after}")) {
        return Err("the script ID and the handoff line do not match".into());
    }
    let digest = Sha256::digest(text.replace(id, &"0".repeat(64)).as_bytes());
    let actual: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    if actual != id { Err("the script ID does not match the script".into()) } else { Ok(actual) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn script(body: &str) -> String {
        let template = format!(
            "#!/bin/sh\n# redvig-release: script=install.sh script-id=@\n{body}\nREDVIG_INSTALL_SCRIPT_ID='@' core install redvig\n"
        );
        let id: String = Sha256::digest(template.replace('@', &"0".repeat(64)).as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        template.replace('@', &id)
    }

    #[test]
    fn the_id_recomputes() {
        let s = script("echo hi");
        let id = script_id("install.sh", s.as_bytes()).unwrap();
        assert!(s.contains(&id));
        assert_ne!(id, script_id("install.sh", script("echo ho").as_bytes()).unwrap());
    }

    #[test]
    fn a_changed_script_wrong_name_or_extra_id_fails() {
        let s = script("echo hi");
        let id = script_id("install.sh", s.as_bytes()).unwrap();
        for (name, text) in [
            ("install.sh", s.replace("echo hi", "echo ho")),
            ("install.ps1", s.clone()),
            ("other.sh", s.clone()),
            ("install.sh", format!("{s}# {id}\n")),
            ("install.sh", s.replace("REDVIG_INSTALL_SCRIPT_ID='", "OTHER='")),
            ("install.sh", s.replace(&id, &"A".repeat(64))),
            ("install.sh", String::new()),
        ] {
            assert!(script_id(name, text.as_bytes()).is_err(), "{name}: {text}");
        }
    }

    #[test]
    fn an_unsigned_script_fails_before_its_content_is_read() {
        let err = verify("install.sh", b"no header here", b"junk", &built_in_keys().unwrap()).unwrap_err();
        assert!(err.contains("armor"), "{err}");
    }

    #[test]
    fn two_release_keys_are_built_in() {
        assert_eq!(built_in_keys().unwrap().len(), 2, "the primary and the backup key");
    }
}
