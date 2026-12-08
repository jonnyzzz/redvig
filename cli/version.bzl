"""Effective-version build settings and rule (issue #8).

`cli/VERSION` holds the base major (one line). The suffix is a string build
flag (`--//cli:version_suffix=<suffix>`, default `""`) and release eligibility
is a bool build flag (`--//cli:release`, default False); both are native
Starlark build settings (`rule(..., build_setting = config.string(flag = True))`
and `config.bool(flag = True)`).

`//cli:effective_version` writes two files next to it:
  - `effective_version.txt`: the effective version with no trailing newline —
    `<major>-dev` with no suffix, `<major>.<suffix>` with one. The core binary
    reads it too (through the two Rust binaries' shared contract), and the
    integration test compares `--version` against this file.
  - `effective_version.env`: `REDVIG_VERSION=<v>` and `REDVIG_RELEASE=0|1`,
    for the `rustc_env_files` attribute of the Rust build.

The rule fails the build if the suffix does not match
`^[0-9A-Za-z][0-9A-Za-z.-]{0,63}$` (empty suffix is fine — that is the dev build).
"""

# The suffix constraint, spelled out because Bazel Starlark has no regex
# module: empty, or `<first><rest>` where first is [0-9A-Za-z] and rest is up
# to 63 chars of [0-9A-Za-z.-] (i.e. ^[0-9A-Za-z][0-9A-Za-z.-]{0,63}$).
_SUFFIX_RE = "^[0-9A-Za-z][0-9A-Za-z.-]{0,63}$"

def _is_valid_suffix(suffix):
    if not suffix:
        return True
    if len(suffix) > 64:
        return False
    if not suffix[:1].isalnum():
        return False
    rest = suffix[1:]
    for ch in rest.elems():
        if not (ch.isalnum() or ch == "." or ch == "-"):
            return False
    return True

_VersionSuffixInfo = provider(
    "The --//cli:version_suffix build setting value",
    fields = {"value": "string"},
)

def _version_suffix_impl(ctx):
    return [_VersionSuffixInfo(value = ctx.build_setting_value)]

version_suffix_flag = rule(
    implementation = _version_suffix_impl,
    build_setting = config.string(flag = True),
    doc = "The --//cli:version_suffix string flag (default \"\").",
)

_ReleaseInfo = provider(
    "The --//cli:release build setting value",
    fields = {"value": "bool"},
)

def _release_impl(ctx):
    return [_ReleaseInfo(value = ctx.build_setting_value)]

release_flag = rule(
    implementation = _release_impl,
    build_setting = config.bool(flag = True),
    doc = "The --//cli:release bool flag (default False).",
)

def _effective_version_impl(ctx):
    suffix = ctx.attr.version_suffix[_VersionSuffixInfo].value
    release = ctx.attr.release[_ReleaseInfo].value

    if not _is_valid_suffix(suffix):
        fail(
            "invalid --//cli:version_suffix value '{0}': must be empty or match {1}".format(
                suffix,
                _SUFFIX_RE,
            ),
        )

    major_file = ctx.file.major_src
    version_out = ctx.outputs.version_out
    env_out = ctx.outputs.env_out

    # The major is read from cli/VERSION at execution time. The suffix is
    # regex-validated above, so it is safe to pass as a $2 shell argument.
    ctx.actions.run_shell(
        mnemonic = "EffectiveVersion",
        progress_message = "Computing effective version of %{label}",
        command = """
major="$(tr -d '[:space:]' < "$1")"
if [ -z "$major" ]; then
  echo "error: cli/VERSION is empty or whitespace-only" >&2
  exit 1
fi
if [ -z "$2" ]; then
  version="$major-dev"
else
  version="$major.$2"
fi
printf '%s' "$version" > "$3"
printf 'REDVIG_VERSION=%s\nREDVIG_RELEASE=%s\n' "$version" "$4" > "$5"
""",
        arguments = [
            major_file.path,
            suffix,
            version_out.path,
            "1" if release else "0",
            env_out.path,
        ],
        inputs = [major_file],
        outputs = [version_out, env_out],
    )

    return [DefaultInfo(files = depset([version_out, env_out]))]

effective_version = rule(
    implementation = _effective_version_impl,
    attrs = {
        "major_src": attr.label(
            mandatory = True,
            allow_single_file = True,
            doc = "The VERSION file holding the base major version (cli/VERSION).",
        ),
        "version_suffix": attr.label(
            mandatory = True,
            providers = [_VersionSuffixInfo],
            doc = "The //cli:version_suffix build setting target.",
        ),
        "release": attr.label(
            mandatory = True,
            providers = [_ReleaseInfo],
            doc = "The //cli:release build setting target.",
        ),
        "version_out": attr.output(
            mandatory = True,
            doc = "The effective version, no trailing newline (e.g. 0-dev).",
        ),
        "env_out": attr.output(
            mandatory = True,
            doc = "REDVIG_VERSION and REDVIG_RELEASE lines for rustc_env_files.",
        ),
    },
    doc = "Writes the effective version (<major>-dev, or <major>.<suffix>) and the REDVIG_* env file.",
)

