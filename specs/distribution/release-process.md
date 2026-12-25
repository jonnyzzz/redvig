# Release process

In short, from a green `main`: `gh workflow run release.yml --ref main`, then approve the signing when GitHub
asks. Before you approve, look at `try-macos`: GitHub's Macs can take hours to start, so no other job waits
for it. The workflow does all the steps below, and lands the publication commit on `main`. If `main` moved
in the meantime, the push fails: rerun the job `land`. Installed copies update within 8 hours.

| Job | Private key | What it does |
|---|---|---|
| `intellij` | none | Tests and builds the IDE module |
| `build` | the IDE key, from the environment `release-build` | Step 1: the five cores |
| `pack` | none | Packs, records, and checks the archives (steps 2 and 3), and renders the scripts of step 4 |
| `try`, `try-macos` | none | Run each packed core on its own system: `--version`, a search, an MCP session |
| `publish` | none | Step 2: the GitHub release, marked as a pre-release |
| `verify` | none | Step 2: downloads every archive and compares it with the record (`tools/release/verify_assets.py`) |
| `sign` | the release key, from the environment `release` | The signatures of step 4 (`tools/release/sign.py`) |
| `land` | none | Steps 3 and 5 (`tools/release/publish.py`, `check.sh`), and starts Pages |
| `promote` | none | Waits until redvig.dev serves the signed scripts (`tools/release/wait_site.py`), then makes the release the latest one |

Both environments accept only runs on `main`, and `release` also waits for the approval of the owner. The
workflow runs only when the owner starts it. No private key is in the repository, except the IDE key of
development builds ([plugin.md](../intellij/plugin.md), § Keys).

1. **Build** the five Rust archives from the candidate source. CI takes the base major from
   `cli/VERSION` and appends a suffix once per candidate. All targets, archive names, and the
   GitHub release tag use that full version. Write it to `dist/install/release/version.txt` in the
   release working tree; it is the render version from here on ([rust.md](../cli/rust.md)). Run each
   packed core on a runner of its own OS and CPU: `tools/release/try_core.py` checks that version, a search,
   and an MCP session.
2. **Publish** the archives to the GitHub release at their canonical URLs ([modules.md](modules.md)).
   The candidate module table takes each archive's size and SHA-256 from the CI build outputs,
   recorded before upload, never from the published assets; download every published asset and
   check it against that record before signing or running anything from it.
   The release stays a pre-release until the publication commit is on `main`, because redvig.dev installs
   the previous version until then. The job `promote` makes it the latest release as soon as redvig.dev
   serves the signed scripts. When Pages fails, the release stays a pre-release: start `pages.yml` again, then
   rerun `promote`.
3. **Validate** the archives before they are published. `tools/release/check_archives.py` checks what is in them:
   the files and their permissions, the notices (equal to a new rendering of `/licenses`), and that each core is stripped, for the right CPU, and loads only
   system libraries ([rust.md](../cli/rust.md), § Binary). `installgen validate` compares them with the module table;
   `tools/release/check.sh` does that again on the published assets.
4. **Render** the scripts from the candidate inputs with `./bazelw build //dist/install:install_scripts`
   and sign those output files as they are, in a container without network, with OpenSSH 10.6p2 or later. `render` already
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

When a check fails after `publish`, no script points at the candidate, so nobody installs it. Delete it with
`gh release delete vVERSION --cleanup-tag`, and start a new run, which has a new version. When the archives are
right and only the upload is broken, delete it and rerun the failed jobs from `publish` on. Never replace a file
of a release that was signed.

Every release is signed, the first one included. To sign without CI, run
`python3 tools/release/sign.py DIR --key ~/.redvig-release/primary` on the rendered scripts.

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

The backup key is never a GitHub secret. Keep it offline and only there.

## PR check

Signatures cover exact bytes, so a change to the templates, the module table, or the generator
between releases would break the published signatures. Pull requests catch that, not the deploy:
`//dist/install:release_match_test` (Layer 1, every OS, every PR) compares the IDs of the rendered
scripts with `dist/install/release/script-ids.txt`, and fails with a message that names this section
when they differ. It also fails when a signature is missing or does not verify. A change that alters
the rendered scripts therefore lands in a publication commit.
Before the first published release, the file does not exist and the test checks only that no
signature is committed without it.
