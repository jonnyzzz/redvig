# redvig

<a href="https://buy.stripe.com/00wbJ29Z91v6fWd7ZnaZi0d"><img align="right" src="brand/assets/coffee.svg" alt="Treat me to a coffee" height="20"></a>

Fast code search for AI agents in large repositories: text, declarations, and uses, from an index. What we measured: [redvig.dev/benchmarks](https://redvig.dev/benchmarks/). The website source for [redvig.dev](https://redvig.dev/) lives in [website/](website/), and the IntelliJ plugin in [intellij/](intellij/) ([specs/intellij/plugin.md](specs/intellij/plugin.md)).

## Privacy

redvig works on your machine and sends us none of your code. Your agent gets the results, and usually sends them to its model provider. At most once a week, redvig sends usage statistics: a random ID, the version, the platform, the number of days with use, and how often each redvig command ran and failed. To turn that off, set the environment variable `REDVIG_ANALYTICS=0` or `DO_NOT_TRACK=1`, or create the file `~/.redvig/no-telemetry`. Updates have their own switch: `~/.redvig/no-update` or `REDVIG_NO_UPDATE=1`. See the [privacy policy](https://redvig.dev/privacy/) and [specs/cli/telemetry.md](specs/cli/telemetry.md).

## Build

Bazel builds the whole repository. You do not need to install it: run the committed wrapper `./bazelw` (`bazelw.cmd` on Windows), which downloads a pinned, checksum-verified [Bazelisk](https://github.com/bazelbuild/bazelisk), which in turn downloads the Bazel version in [.bazelversion](.bazelversion). Nothing else is needed: Hugo is downloaded the same way.

```sh
./bazelw test //...                  # build and test everything
./bazelw build //website:site        # production site in bazel-bin/website/site/
./bazelw run //website:dev           # live-reload preview at http://localhost:1313/
./bazelw run //website:dev -- 8080   # preview on another port
./bazelw build //intellij:plugin     # IntelliJ plugin in bazel-bin/intellij/redvig-intellij.zip
```

Hugo is a pinned, checksum-verified release binary ([tools/hugo/extensions.bzl](tools/hugo/extensions.bzl)), and the layout refuses to render outside Bazel. The first run downloads Bazel and Hugo. Dev mode serves from memory, includes drafts, and rebuilds when files under `website/` change. See [specs/build/bazel.md](specs/build/bazel.md) for how the build is set up.

## GitHub Pages

Pages is set to deploy from **GitHub Actions** with the custom domain `redvig.dev`. To set it up again with `gh`, run:

```sh
gh api -X POST repos/jonnyzzz/redvig/pages -f build_type=workflow
gh api -X PUT repos/jonnyzzz/redvig/pages -f cname=redvig.dev
```

The [deploy workflow](.github/workflows/pages.yml) runs when website files change on `main` and can also be run manually. Hugo copies [CNAME](website/static/CNAME) into the artifact. The Pages setting controls the domain for Actions deployments.

Configure the domain's public DNS separately, then enable **Enforce HTTPS** in Pages once GitHub issues the certificate.

## The redvig CLI

The core binary lives in [cli/](cli/) (`redvig`, Rust). A `Cargo.toml` workspace sits next to
the Bazel build so `cargo test` works for developers; Bazel is still the root build. The release
profile (`[profile.release]` in [cli/Cargo.toml](cli/Cargo.toml)) is `lto = "fat"`,
`codegen-units = 1`, `strip = "symbols"`, `opt-level = 3`; CI builds the binary with Bazel's
`--config=release`, which applies the same settings.

[benchmarks/search/](benchmarks/search/README.md) compares its search with ripgrep on large repositories.

### Test-only seams

Integration tests set `REDVIG_NO_PATH_REGISTRATION` to keep the real user registry out of the
way. It is a test-only seam, not a supported user flag: the install scripts never set it, and the
default binary always registers `~/.redvig/bin` on the user PATH.
