"""The `install_scripts` rule: renders install.sh and install.ps1.

`installgen render` is pure — templates + the render version + the module table
are its only inputs, and it writes every value as a quoted literal escaped for the
script's language (see specs/distribution/install-scripts.md). The rendered scripts
are byte-stable outputs, shared with the website build and the test goldens.
"""

def _install_scripts_impl(ctx):
    args = ctx.actions.args()
    args.add("render")
    args.add("--version-file")
    args.add(ctx.file.version_file.path)
    args.add("--modules")
    args.add(ctx.file.modules_json.path)
    args.add("--template-sh")
    args.add(ctx.file.template_sh.path)
    args.add("--template-ps")
    args.add(ctx.file.template_ps.path)

    out_sh = ctx.actions.declare_file("install.sh")
    out_ps = ctx.actions.declare_file("install.ps1")
    args.add("--out-sh")
    args.add(out_sh.path)
    args.add("--out-ps")
    args.add(out_ps.path)

    # installgen validates the effective version file (the effective-version
    # charset, e.g. 0-dev or 0.42.1-gabcdef123456) before baking it in:
    # a bad version makes the build fail here.
    ctx.actions.run(
        executable = ctx.executable._installgen,
        arguments = [args],
        inputs = [
            ctx.file.template_sh,
            ctx.file.template_ps,
            ctx.file.modules_json,
            ctx.file.version_file,
        ],
        outputs = [out_sh, out_ps],
        mnemonic = "InstallScripts",
        progress_message = "Rendering install scripts",
        # Render has no side effects beyond the declared inputs, so it can run
        # on remote executors and be shared through the disk cache.
        execution_requirements = {"block-network": "1"},
    )

    return [DefaultInfo(files = depset([out_sh, out_ps]))]


install_scripts = rule(
    implementation = _install_scripts_impl,
    doc = "Renders install.sh and install.ps1 from the templates, the render version, and the module table.",
    attrs = {
        "version_file": attr.label(
            doc = "The render version file (//dist/install:render_version): release/version.txt, or <major>-dev before the first release. Never the core's effective version.",
            mandatory = True,
            allow_single_file = True,
        ),
        "modules_json": attr.label(
            doc = "The module table baked into the scripts.",
            mandatory = True,
            allow_single_file = True,
        ),
        "template_sh": attr.label(
            doc = "The POSIX install.sh template.",
            mandatory = True,
            allow_single_file = True,
        ),
        "template_ps": attr.label(
            doc = "The PowerShell install.ps1 template.",
            mandatory = True,
            allow_single_file = True,
        ),
        "_installgen": attr.label(
            doc = "The installgen binary (//cli/installgen).",
            default = "//cli:installgen",
            executable = True,
            allow_single_file = True,
            cfg = "exec",
        ),
    },
)
