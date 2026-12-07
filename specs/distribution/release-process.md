# Release process

1. **Third-party modules:** in v1 there are none — the core is self-contained. If a third module
   ships, pick the exact vendor builds, check their vendor signatures, record URL, version,
   SHA-256, and size. Update their files in `/licenses`.
2. **Build** our modules. The core includes `THIRD-PARTY-NOTICES.txt`, generated from `/licenses`.
3. **Publish** the GitHub release `v<version>` with our archives. The canonical URLs for the core
   archives are the release-asset paths under that tag (see [modules.md](modules.md)).
4. **Validate** the release with `installgen validate` — a Layer 5 release check, a manual Bazel
   target tagged `manual` + `requires-network`, run only by the release workflow with its own filter.
   The expected size comes from the row's `size` field in `modules.json`; the checks are the size,
   SHA-256, `path` existence, and the license id. This is the step that checks the archives; `render`
   (used by the build) never does.
5. **Sign** both scripts offline, with the primary key in `ssh-agent`:
   `ssh-keygen -Y sign -n redvig-release -f primary.pub install.sh` (and the same for `install.ps1`).
   Check both signatures with the same verifier code the binary uses. The scripts themselves are not
   hand-edited or committed anywhere: the site renders them from `dist/install/` on every build, so
   the rendered scripts are the only source. Until signing lands, no `.sig` is published and
   auto-update stays off — that is a release state, not a config switch.
6. **Commit** the two `.sig` files to `dist/install/release/` (`install.sh.sig` / `install.ps1.sig`)
   on `main`. The site test verifies each `.sig` against the rendered script it ships with (after
   signing lands); the Pages workflow picks up `dist/**` and publishes the site. From then on, new
   installs and running copies get the new release.

The private key never leaves the operator's machine. Signing never runs in CI.

## CI check before deploy

A job separate from the Hugo build (which runs without network) fails the deploy unless:

- both `.sig` files verify against `distribution/allowed_signers`;
- both `.sig` files verify with the verifier from the previous release's binary (what installed
  copies will run);
- both header lines name the same version; if the scripts changed, that version is newer than the one
  already published;
- every module URL in the scripts exists. This is what makes step 3 come before step 6.
