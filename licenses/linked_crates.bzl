"""Lists the crates that a Rust binary links, one <name>-<version> in a line, for //licenses:inventory_test."""

load("@rules_rust//rust:rust_common.bzl", "CrateInfo", "DepInfo")

def _linked_crates_impl(ctx):
    binary = ctx.attr.binary
    lines = {}
    for crate in binary[DepInfo].transitive_crates.to_list():
        # The repositories of crate_universe are named <hub>__<name>-<version>. Procedural macros run in
        # the compiler, and are not in the binary.
        if crate.type != "proc-macro" and "__" in crate.owner.repo_name:
            lines[crate.owner.repo_name.split("__")[-1]] = True
    out = ctx.actions.declare_file(ctx.label.name + ".txt")
    ctx.actions.write(out, "\n".join(sorted(lines)) + "\n")
    return DefaultInfo(files = depset([out]))

linked_crates = rule(
    implementation = _linked_crates_impl,
    attrs = {"binary": attr.label(mandatory = True, providers = [[CrateInfo, DepInfo]])},
)
