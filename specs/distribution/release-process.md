# Release process

1. **Build** the five Rust archives from the candidate source. CI takes the base major from
   `cli/VERSION` and appends a suffix once per candidate. All targets, archive names, and the
   GitHub release tag use that full version. Save the CI-produced version for the publication
   commit at `dist/install/release/version.txt`.
2. **Publish** the archives to the GitHub release at their canonical URLs ([modules.md](modules.md)).
   Prepare the candidate module table with each archive's URL, size, SHA-256, and path.
3. **Validate** the archived artifacts with `installgen validate`. Its Layer 5 target is
   `manual` and `requires-network`. Run the checks against the candidate module table and published
   assets.
4. **Render** the scripts from the candidate inputs with `./bazelw build //dist/install:install_scripts`
   and sign those output files as they are, offline, with OpenSSH 10.6p2 or later. `render` already
   writes the final bytes, line endings included ([signing.md](signing.md)), so no step between
   render and signing may touch them: no editor, no `unix2dos`, no copy through a Git checkout. Use a
   hybrid `mldsa44-ed25519` key, for example
   `ssh-keygen -Y sign -n redvig-release -f primary.pub bazel-bin/dist/install/install.sh` and the
   same for `install.ps1`. Check both with the release verifier.
5. **Commit** the generated version, module table, changed render inputs, both signatures, and the
   two script IDs in one publication commit. Put the signatures and `script-ids.txt` (one line per
   script: `install.sh <id>`, `install.ps1 <id>`) in `dist/install/release/`. Land script-changing
   inputs together with the signatures. Pages renders from that commit and publishes the exact
   scripts and their signatures together. Unrelated site builds keep using the recorded release
   version and verify that the rendered scripts still match.

The private keys stay with the release operator. CI verifies signatures. Before the signed
updater lands, the site can publish both installers without signatures and auto-update stays off.

## CI check before deploy

For releases with installers, Pages deployment depends on successful Layer 5 checks for the exact
publication commit. The gate checks that:

- each archive matches the release table, is available at its published URL, and contains the
  binary for the declared platform with the recorded CI-generated version;
- the rendered scripts match the candidate inputs and have valid script IDs;
- for a signed release, both detached signatures verify against the keys in
  `distribution/allowed_signers` using the candidate verifier;
- once a verifier-equipped release has shipped, both signatures also verify using that previous
  release's verifier and trust keys. The first signed release can bootstrap with the candidate
  verifier if no earlier release shipped one.

Require both signatures for every release following the first signed release.

## PR check

Signatures cover exact bytes, so a change to the templates, the module table, or the generator
between releases would break the published signatures. Pull requests catch that, not the deploy:
`//dist/install:release_match_test` (Layer 1, every OS, every PR) compares the IDs of the rendered
scripts with `dist/install/release/script-ids.txt`, and fails with a message that names this section
when they differ. A change that alters the rendered scripts therefore lands in a publication commit.
Before the first published release, the file does not exist and the test checks only that no
signature is committed without it.
