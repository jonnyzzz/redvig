# Signed updates

The install one-liners trust HTTPS to `redvig.dev`. Automatic updates also require a
post-quantum signature that verifies with a key built into the installed binary.

## What is signed

Each installer has a detached signature. There is no separate manifest.

```
https://redvig.dev/install.sh      https://redvig.dev/install.sh.sig
https://redvig.dev/install.ps1     https://redvig.dev/install.ps1.sig
```

The signature covers the exact published script bytes. The second line of `install.sh` and the
first line of `install.ps1` identify the installer and its contents:

```
# redvig-release: script=<install.sh|install.ps1> script-id=<sha256>
```

The generator renders the complete script with 64 ASCII zeros in the `script-id` field, hashes
those bytes with SHA-256, and replaces the zeros with the lowercase hex digest. This includes the
final line endings. When the updater verifies the signature, it then checks the header, filename,
and digest using the same procedure. The script passes its embedded ID to the core during install,
so the same identity is available when the installer runs from a pipe. The two platforms' scripts
have independent identities. Release versions are labels for builds and archives. The updater
compares script IDs for equality.

## Signature format

- OpenSSH armored `SSHSIG` version 1, hash `sha512`, namespace `redvig-release`.
- Key and signature algorithm `ssh-mldsa44-ed25519` from OpenSSH 10.6. Verification requires both
  the ML-DSA-44 and Ed25519 components of the hybrid signature. Reject other algorithms, including
  Ed25519 alone and the experimental key type with the `@openssh.com` suffix.
- The key in the signature must match one of the public keys built into the binary. The binary
  verifies in process, with no system signing tool or runtime key loading.
- Malformed input is a verification failure. Limit each signature to 16 KiB and each script to
  1 MiB.

Use OpenSSH 10.6p2 or later for offline signing and interoperability fixtures. See the
[OpenSSH release notes](https://www.openssh.org/releasenotes.html#10.6) and
[NIST FIPS 204](https://csrc.nist.gov/pubs/fips/204/final).

## Keys

Embed two public keys from `distribution/allowed_signers`. Either hybrid key can verify a release:
the primary signs normal releases and the backup stays offline. The private keys stay with the
release operator.

To rotate keys, first publish a binary with the new key set using a key current installations
already trust. Later releases can use the new key. Users who missed the transition can rerun the
install one-liner.
