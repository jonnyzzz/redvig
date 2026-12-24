# Release process

In short, from a green `main`:

```sh
gh workflow run release.yml --ref main                 # steps 1 and 2: archives on a GitHub release
python3 tools/release/publish.py <run id>              # steps 3 and 4: check, render, sign, verify
git switch -c release-<version> && git commit -a       # step 5: the publication commit, as a pull request
```

After the merge, Pages checks the release and deploys it. Installed copies update within 8 hours.

1. **Build** the five Rust archives from the candidate source. CI takes the base major from
   `cli/VERSION` and appends a suffix once per candidate. All targets, archive names, and the
   GitHub release tag use that full version. Write it to `dist/install/release/version.txt` in the
   release working tree; it is the render version from here on ([rust.md](../cli/rust.md)). Run each
   archive's `--version` on a runner of its own OS and CPU and check it prints that version.
2. **Publish** the archives to the GitHub release at their canonical URLs ([modules.md](modules.md)).
   The candidate module table takes each archive's size and SHA-256 from the CI build outputs,
   recorded before upload, never from the published assets; download every published asset and
   check it against that record before signing or running anything from it.
3. **Validate** the archived artifacts with `installgen validate`. Its Layer 5 target is
   `manual` and `requires-network`. Run the checks against the candidate module table and published
   assets. `tools/release/check.sh` does it.
4. **Render** the scripts from the candidate inputs with `./bazelw build //dist/install:install_scripts`
   and sign those output files as they are, offline, with OpenSSH 10.6p2 or later. `render` already
   writes the final bytes, line endings included ([signing.md](signing.md)), so no step between
   render and signing may touch them: no editor, no `unix2dos`, no copy through a Git checkout. Use a
   hybrid `mldsa44-ed25519` key, for example
   `ssh-keygen -Y sign -n redvig-release -f primary.pub bazel-bin/dist/install/install.sh` and the
   same for `install.ps1`. Check both with `redvig verify-script` from the candidate's Linux x64
   archive ([../cli/README.md](../cli/README.md)).
5. **Commit** the generated version, module table, changed render inputs, both signatures, and the
   two script IDs in one publication commit. Put the signatures and `script-ids.txt` (one line per
   script: `install.sh <id>`, `install.ps1 <id>`) in `dist/install/release/`. Land script-changing
   inputs together with the signatures. Pages renders from that commit and publishes the exact
   scripts and their signatures together. Unrelated site builds keep using the recorded release
   version and verify that the rendered scripts still match.

The private keys stay with the release operator. CI verifies signatures. Every release is signed,
the first one included.

## CI check before deploy

The Pages workflow runs `tools/release/check.sh` on the exact commit and site it is about to deploy,
and does not deploy when it fails. It checks that:

- each archive matches the release table, is available at its published URL, and contains the
  binary for the declared platform: its executable format and machine type (ELF, Mach-O, or PE,
  and the CPU) match, and the release workflow ran its `--version` on a runner of its own OS and CPU
  and saw the recorded version;
- the rendered scripts match the candidate inputs and have valid script IDs;
- for a signed release (none before the signed updater ships), both detached signatures verify with `redvig verify-script` from the
  candidate's Linux x64 archive, whose embedded keys match `distribution/allowed_signers`;
- once a verifier-equipped release has shipped, both signatures also verify with
  `redvig verify-script` from the previous release's Linux x64 archive, downloaded from its
  published URL and checked against the size and SHA-256 in that release's publication commit
  before it is unpacked or run. This proves that installations already in the field accept the new scripts. The
  first signed release bootstraps with the candidate alone.

Require both signatures for every release following the first signed release.

The keys are in `~/.redvig-release/` on the operator's machine. Keep the backup key offline and only there.

## PR check

Signatures cover exact bytes, so a change to the templates, the module table, or the generator
between releases would break the published signatures. Pull requests catch that, not the deploy:
`//dist/install:release_match_test` (Layer 1, every OS, every PR) compares the IDs of the rendered
scripts with `dist/install/release/script-ids.txt`, and fails with a message that names this section
when they differ. It also fails when a signature is missing or does not verify. A change that alters
the rendered scripts therefore lands in a publication commit.
Before the first published release, the file does not exist and the test checks only that no
signature is committed without it.
