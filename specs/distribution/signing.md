# Signed updates

The install one-liners trust HTTPS to `redvig.dev`. Automatic updates also require a
post-quantum signature that verifies with a key built into the installed binary.

## Threat model

- **Install** (`curl | sh`, `irm | iex`) trusts HTTPS to `redvig.dev`. No signature is involved: if
  HTTPS is broken, a signature fetched over the same connection cannot help.
- **Auto-update** is the one place a signature is checked. An installed redvig runs code from the
  network with no human watching, on every machine at once. So it runs a new install script only if
  the script is signed by a key the **old, already installed** version has built in.

This follows our previous version: a detached `SSHSIG` file next to the signed file, verified
natively against public keys embedded in the binary. redvig uses a hybrid post-quantum key instead of
Ed25519 alone.

### Accepted: rollback and flicker

The updater compares script IDs for equality only. It never orders releases: there is no version or
sequence comparison, on purpose. The downsides, which we accept:

- **Rollback.** Anyone who can serve files as `redvig.dev` (a compromised host, CDN, or DNS) can serve
  an older, validly signed installer, and installations will run it. The signature still guarantees
  that only scripts we signed ever run, so a rollback can only install a release we published. To
  make an old release ineligible, rotate the keys (§ Keys): binaries built with the new key set reject
  scripts signed with the retired key.
- **Flicker.** A stale cache can serve the previous signed installer for a while, for example when CDN
  edges disagree. A session can then switch between two releases at successive checks. The installer
  keeps every module version on disk (`binaries/<module>-<os>-<cpu>-<version>-<sha12>/`) and skips a
  directory that is already present, so switching back only rewrites the launcher, with no new
  download. It lasts only until every edge serves the newest script, a few check intervals
  (3–8 h each) at most.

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

The ID appears twice in the script: in the header and in the literal the script hands to the core,
because a script read from a pipe cannot read itself. The generator renders the complete script with
64 ASCII zeros in both places, hashes those bytes with SHA-256, and replaces both with the lowercase
hex digest. The handoff literal has one canonical form per script: `REDVIG_INSTALL_SCRIPT_ID='<id>'` in
`install.sh` and `'REDVIG_INSTALL_SCRIPT_ID', '<id>'` in `install.ps1`. The ID occurs exactly twice
in a valid script, once in the header field and once in that form; any other count, or a handoff
ID that differs from the header's, fails verification. To recompute, replace both occurrences with
the 64 zeros and hash. The generator writes
the final bytes itself, line endings included: LF for `install.sh` and CRLF for `install.ps1`,
whatever line endings the templates have in the checkout. Nothing changes the bytes after `render`:
the release signs the Bazel outputs as they are, and the site serves those same outputs
([release-process.md](release-process.md)). When the updater verifies the signature, it then checks the header, filename,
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
