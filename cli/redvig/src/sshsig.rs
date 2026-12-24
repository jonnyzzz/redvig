//! Native verification of OpenSSH `SSHSIG` signatures made with the hybrid
//! `ssh-mldsa44-ed25519` key type (specs/distribution/signing.md).
//!
//! Formats: OpenSSH's PROTOCOL.sshsig for the envelope, and
//! draft-miller-sshm-mldsa44-ed25519-composite-sigs (OpenSSH 10.6) for the
//! composite signature. Both components must verify. Everything here works on
//! untrusted bytes: malformed input is an `Err`, never a panic.

use ed25519_dalek::{Signature as EdSignature, VerifyingKey as EdKey};
use ml_dsa::{EncodedSignature, EncodedVerifyingKey, MlDsa44, Signature as MlSignature, VerifyingKey as MlKey};
use sha2::{Digest, Sha512};

const KEY_TYPE: &[u8] = b"ssh-mldsa44-ed25519";
const MAGIC: &[u8] = b"SSHSIG";
const BEGIN: &str = "-----BEGIN SSH SIGNATURE-----";
const END: &str = "-----END SSH SIGNATURE-----";
const COMPOSITE_PREFIX: &[u8] = b"CompositeAlgorithmSignatures2025";
const COMPOSITE_LABEL: &[u8] = b"COMPSIG-MLDSA44-Ed25519-SHA512";

const ML_PK: usize = 1312;
const ML_SIG: usize = 2420;
const ED_PK: usize = 32;
const ED_SIG: usize = 64;

/// The namespace every release signature uses.
pub const NAMESPACE: &str = "redvig-release";
/// The largest signature file the updater accepts.
pub const MAX_SIGNATURE: usize = 16 * 1024;

/// A trusted public key: the raw composite key, ML-DSA-44 then Ed25519.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PublicKey(Vec<u8>);

/// Reads the keys of an `allowed_signers` file. Blank lines and `#` comments
/// are skipped; any other line must hold a hybrid key, so a typo in the
/// committed file fails the tests instead of silently dropping a key.
pub fn parse_allowed_signers(text: &str) -> Result<Vec<PublicKey>, String> {
    let mut keys = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let mut words = line.split_whitespace();
        words
            .find(|w| w.as_bytes() == KEY_TYPE)
            .ok_or("allowed_signers: a line has no ssh-mldsa44-ed25519 key")?;
        let blob = base64(words.next().ok_or("allowed_signers: a key has no data")?)?;
        keys.push(PublicKey(public_key(&blob)?.to_vec()));
    }
    Ok(keys)
}

/// Verifies an armored signature over `message` against `trusted`.
pub fn verify(message: &[u8], armored: &[u8], namespace: &str, trusted: &[PublicKey]) -> Result<(), String> {
    if armored.len() > MAX_SIGNATURE {
        return Err("the signature is over 16 KiB".into());
    }
    let blob = dearmor(armored)?;
    let mut r = Reader(&blob);
    if r.take(MAGIC.len())? != MAGIC {
        return Err("not an SSHSIG signature".into());
    }
    if r.u32()? != 1 {
        return Err("unsupported SSHSIG version".into());
    }
    let key = public_key(r.string()?)?;
    let got_namespace = r.string()?;
    let reserved = r.string()?;
    let hash_alg = r.string()?;
    let signature = r.string()?;
    r.end()?;

    if got_namespace != namespace.as_bytes() {
        return Err("wrong signature namespace".into());
    }
    if hash_alg != b"sha512" {
        return Err("unsupported signature hash".into());
    }
    if !trusted.iter().any(|t| t.0 == key) {
        return Err("signed by an unknown key".into());
    }

    let mut s = Reader(signature);
    if s.string()? != KEY_TYPE {
        return Err("unsupported signature algorithm".into());
    }
    let composite = s.string()?;
    s.end()?;
    if composite.len() != ML_SIG + ED_SIG {
        return Err("bad signature length".into());
    }

    // The bytes OpenSSH signs, then the composite message built from them.
    let mut signed = MAGIC.to_vec();
    for part in [got_namespace, reserved, hash_alg, &Sha512::digest(message)[..]] {
        signed.extend_from_slice(&(part.len() as u32).to_be_bytes());
        signed.extend_from_slice(part);
    }
    let mut m = Vec::new();
    m.extend_from_slice(COMPOSITE_PREFIX);
    m.extend_from_slice(COMPOSITE_LABEL);
    m.push(0); // empty context
    m.extend_from_slice(&Sha512::digest(&signed));

    let (ml_key, ed_key) = key.split_at(ML_PK);
    let (ml_sig, ed_sig) = composite.split_at(ML_SIG);
    if !verify_ml_dsa(&m, ml_key, ml_sig) || !verify_ed25519(&m, ed_key, ed_sig) {
        return Err("the signature does not match".into());
    }
    Ok(())
}

fn verify_ml_dsa(message: &[u8], key: &[u8], sig: &[u8]) -> bool {
    let Ok(key) = EncodedVerifyingKey::<MlDsa44>::try_from(key) else { return false };
    let Ok(sig) = EncodedSignature::<MlDsa44>::try_from(sig) else { return false };
    let Some(sig) = MlSignature::<MlDsa44>::decode(&sig) else { return false };
    MlKey::<MlDsa44>::decode(&key).verify_with_context(message, COMPOSITE_LABEL, &sig)
}

fn verify_ed25519(message: &[u8], key: &[u8], sig: &[u8]) -> bool {
    let (Ok(key), Ok(sig)) = (<[u8; ED_PK]>::try_from(key), <[u8; ED_SIG]>::try_from(sig)) else { return false };
    let Ok(key) = EdKey::from_bytes(&key) else { return false };
    key.verify_strict(message, &EdSignature::from_bytes(&sig)).is_ok()
}

/// The raw composite key inside an SSH public key blob.
fn public_key(blob: &[u8]) -> Result<&[u8], String> {
    let mut r = Reader(blob);
    if r.string()? != KEY_TYPE {
        return Err("not an ssh-mldsa44-ed25519 key".into());
    }
    let key = r.string()?;
    r.end()?;
    if key.len() != ML_PK + ED_PK {
        return Err("bad public key length".into());
    }
    Ok(key)
}

fn dearmor(armored: &[u8]) -> Result<Vec<u8>, String> {
    let text = std::str::from_utf8(armored).map_err(|_| "the signature is not text")?;
    let body = text
        .strip_prefix(BEGIN)
        .and_then(|t| t.trim_end().strip_suffix(END))
        .ok_or("the signature has no SSH SIGNATURE armor")?;
    base64(&body.split_ascii_whitespace().collect::<String>())
}

/// Strict padded base64.
pub fn base64(text: &str) -> Result<Vec<u8>, String> {
    let bad = || "bad base64".to_string();
    let bytes = text.as_bytes();
    if bytes.is_empty() || !bytes.len().is_multiple_of(4) {
        return Err(bad());
    }
    let pad = bytes.iter().rev().take_while(|b| **b == b'=').count();
    if pad > 2 {
        return Err(bad());
    }
    let data = &bytes[..bytes.len() - pad];
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    let (mut acc, mut bits) = (0u32, 0);
    for b in data {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return Err(bad()),
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    if acc != 0 { Err(bad()) } else { Ok(out) }
}

/// A cursor over the SSH wire encoding.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let (head, tail) = self.0.split_at_checked(n).ok_or("truncated data")?;
        self.0 = tail;
        Ok(head)
    }
    fn u32(&mut self) -> Result<u32, String> {
        let b = self.take(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn string(&mut self) -> Result<&'a [u8], String> {
        let n = self.u32()? as usize;
        self.take(n)
    }
    fn end(&self) -> Result<(), String> {
        if self.0.is_empty() { Ok(()) } else { Err("trailing data".into()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // OpenSSH's own vector: regress/unittests/sshsig/testdata at V_10_6_P2.
    const DATA: &[u8] = include_bytes!("../testdata/openssh/signed-data");
    const SIG: &[u8] = include_bytes!("../testdata/openssh/mldsa44-ed25519.sig");
    const PUB: &str = include_str!("../testdata/openssh/mldsa44-ed25519.pub");

    fn keys() -> Vec<PublicKey> {
        parse_allowed_signers(PUB).unwrap()
    }

    fn armor(blob: &[u8]) -> Vec<u8> {
        const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut s = format!("{BEGIN}\n");
        for c in blob.chunks(3) {
            let n = c.iter().fold(0u32, |a, b| (a << 8) | u32::from(*b)) << (8 * (3 - c.len()));
            for i in 0..4 {
                s.push(if i <= c.len() { T[(n >> (18 - 6 * i)) as usize & 63] as char } else { '=' });
            }
        }
        s.push_str(&format!("\n{END}\n"));
        s.into_bytes()
    }

    #[test]
    fn accepts_the_openssh_vector() {
        verify(DATA, SIG, "unittest", &keys()).unwrap();
        verify(DATA, &armor(&dearmor(SIG).unwrap()), "unittest", &keys()).unwrap();
    }

    #[test]
    fn rejects_a_changed_message_namespace_or_key() {
        let mut data = DATA.to_vec();
        data[0] ^= 1;
        assert!(verify(&data, SIG, "unittest", &keys()).is_err());
        assert!(verify(DATA, SIG, NAMESPACE, &keys()).unwrap_err().contains("namespace"));
        assert!(verify(DATA, SIG, "unittest", &[]).unwrap_err().contains("unknown key"));
        assert!(verify(DATA, SIG, "unittest", &[PublicKey(vec![0; ML_PK + ED_PK])]).is_err());
    }

    #[test]
    fn both_components_are_required() {
        let blob = dearmor(SIG).unwrap();
        // The composite signature is the tail: ML-DSA-44, then Ed25519.
        for at in [blob.len() - ED_SIG - ML_SIG + 5, blob.len() - ED_SIG + 5] {
            let mut bad = blob.clone();
            bad[at] ^= 1;
            assert_eq!(verify(DATA, &armor(&bad), "unittest", &keys()).unwrap_err(), "the signature does not match");
        }
    }

    #[test]
    fn malformed_input_is_an_error() {
        let blob = dearmor(SIG).unwrap();
        for n in (0..blob.len()).step_by(7) {
            assert!(verify(DATA, &armor(&blob[..n]), "unittest", &keys()).is_err(), "prefix {n}");
        }
        let mut long = blob.clone();
        long.push(0);
        assert!(verify(DATA, &armor(&long), "unittest", &keys()).is_err());
        for junk in [&b""[..], b"-----BEGIN SSH SIGNATURE-----", b"\xff\xfe", &[b'A'; MAX_SIGNATURE + 1]] {
            assert!(verify(DATA, junk, "unittest", &keys()).is_err());
        }
    }

    #[test]
    fn rejects_an_ed25519_signature() {
        fn string(out: &mut Vec<u8>, part: &[u8]) {
            out.extend_from_slice(&(part.len() as u32).to_be_bytes());
            out.extend_from_slice(part);
        }
        // What `ssh-keygen -Y sign` writes for an ssh-ed25519 key.
        let (mut key, mut signature) = (Vec::new(), Vec::new());
        string(&mut key, b"ssh-ed25519");
        string(&mut key, &[7; ED_PK]);
        string(&mut signature, b"ssh-ed25519");
        string(&mut signature, &[7; ED_SIG]);
        let mut blob = b"SSHSIG\0\0\0\x01".to_vec();
        for part in [&key[..], b"unittest", b"", b"sha512", &signature] {
            string(&mut blob, part);
        }
        assert_eq!(verify(DATA, &armor(&blob), "unittest", &keys()).unwrap_err(), "not an ssh-mldsa44-ed25519 key");
    }

    #[test]
    fn rejects_ed25519_only_and_experimental_key_types() {
        let err = parse_allowed_signers("a ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA").unwrap_err();
        assert!(err.contains("no ssh-mldsa44-ed25519 key"));
        assert!(parse_allowed_signers(&PUB.replace("ssh-mldsa44-ed25519", "ssh-mldsa44-ed25519@openssh.com")).is_err());
        assert!(parse_allowed_signers("# only a comment\n\n").unwrap().is_empty());
    }
}
