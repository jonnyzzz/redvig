//! Test-only release signer: makes the same `SSHSIG` files as
//! `ssh-keygen -Y sign` with an `ssh-mldsa44-ed25519` key, from a fixed seed,
//! so update tests need no OpenSSH 10.6. Never used for a release.
//!
//!   test_signer public SEED            prints an allowed_signers line
//!   test_signer sign SEED FILE         writes FILE.sig

use ed25519_dalek::Signer as _;
use ml_dsa::{ExpandedSigningKey, MlDsa44};
use sha2::{Digest, Sha512};

const KEY_TYPE: &[u8] = b"ssh-mldsa44-ed25519";
const LABEL: &[u8] = b"COMPSIG-MLDSA44-Ed25519-SHA512";

fn string(out: &mut Vec<u8>, part: &[u8]) {
    out.extend_from_slice(&(part.len() as u32).to_be_bytes());
    out.extend_from_slice(part);
}

fn base64(blob: &[u8]) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::new();
    for c in blob.chunks(3) {
        let n = c.iter().fold(0u32, |a, b| (a << 8) | u32::from(*b)) << (8 * (3 - c.len()));
        for i in 0..4 {
            s.push(if i <= c.len() { T[(n >> (18 - 6 * i)) as usize & 63] as char } else { '=' });
        }
    }
    s
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let seed = [args[1].parse::<u8>().expect("SEED is 0..255"); 32];
    let ml = ExpandedSigningKey::<MlDsa44>::from_seed(&seed.into());
    let ed = ed25519_dalek::SigningKey::from_bytes(&seed);

    let mut raw = ml.verifying_key().encode().to_vec();
    raw.extend_from_slice(ed.verifying_key().as_bytes());
    let mut public = Vec::new();
    string(&mut public, KEY_TYPE);
    string(&mut public, &raw);
    if args[0] == "public" {
        println!("test namespaces=\"redvig-release\" ssh-mldsa44-ed25519 {} seed-{}", base64(&public), args[1]);
        return;
    }

    let message = std::fs::read(&args[2]).expect("cannot read FILE");
    let mut signed = b"SSHSIG".to_vec();
    for part in [&b"redvig-release"[..], b"", b"sha512", &Sha512::digest(&message)] {
        string(&mut signed, part);
    }
    let mut m = b"CompositeAlgorithmSignatures2025".to_vec();
    m.extend_from_slice(LABEL);
    m.push(0);
    m.extend_from_slice(&Sha512::digest(&signed));
    let mut composite = ml.sign_deterministic(&m, LABEL).expect("ML-DSA").encode().to_vec();
    composite.extend_from_slice(&ed.sign(&m).to_bytes());

    let mut signature = Vec::new();
    string(&mut signature, KEY_TYPE);
    string(&mut signature, &composite);
    let mut blob = b"SSHSIG\0\0\0\x01".to_vec();
    for part in [&public[..], b"redvig-release", b"", b"sha512", &signature] {
        string(&mut blob, part);
    }
    let text = format!("-----BEGIN SSH SIGNATURE-----\n{}\n-----END SSH SIGNATURE-----\n", base64(&blob));
    std::fs::write(format!("{}.sig", args[2]), text).expect("cannot write FILE.sig");
}
