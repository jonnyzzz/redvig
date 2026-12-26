//! What an agent reads before it uses a tool (specs/cli/search.md § MCP). A client sends these texts to the model with
//! each request, so they are short: when to use the tool, the arguments that matter most, and the limits. `--help` has
//! the rest.

/// The `instructions` of the MCP server.
const INSTRUCTIONS: &str = "\
redvig has an index of this whole Git repository that follows each change. For a name in code, call its tools first, once, \
and do not repeat the search with grep: refs for the uses, callers, and implementations; def for the declaration; symbols for a \
part of a name; outline for a file or the function around a line; code for a shape such as `foo($X, null)`; package for a package. \
When refs says that no other line has the word, the answer is complete.
They know Java, Kotlin, C, C++, Go, Python, JavaScript, TypeScript, and Rust. For all else, rg has the options of ripgrep.
Each tool takes `args`, one argument per item, without shell quoting. [\"--help\"] prints all options.
";

/// The `instructions` of the MCP server. An agent often wants several steps in one command, so they say how a shell calls redvig.
pub fn instructions() -> String {
    let launcher = crate::home::user_home_dir().ok().map(|h| h.join(crate::home::HOME_DIR).join("bin").join(if cfg!(windows) { "redvig.cmd" } else { "redvig" }));
    let program = launcher.filter(|l| l.is_file()).or_else(|| std::env::current_exe().ok());
    let Some(program) = program.as_deref().and_then(|p| p.to_str()) else { return INSTRUCTIONS.into() };
    format!("{INSTRUCTIONS}In a shell, for pipes and several steps at once, the same commands are: {program} refs NAME (more: --help)\n")
}

pub const RG: &str = "\
Search text in files, as ripgrep, from an index. args: [\"-n\", \"-t\", \"java\", \"some regex\", \"src\"]. No PCRE2.";

pub const OUTLINE: &str = "\
The declarations of files with their lines. args: [\"FILE\", ...], or [\"FILE:120,340\"] for only the functions around these lines.";

pub const SYMBOLS: &str = "\
Find declarations by a part of the name. args: [\"REGEX\"], [\"--glob\", \"*Provider\"], [\"--camel\", \"UsProv\"], \
[\"-k\", \"class,interface\", \"REGEX\", \"PATH\"].";

pub const DEF: &str = "\
Find where a name is declared. args: [\"NAME\"], [\"Type.member\"], or [\"FILE:LINE:COL\"] for the name at that place. \
Names are matched, not types: the most likely comes first.";

pub const REFS: &str = "\
Find every use of a name, each with the function around it and its lines, then the other lines with the word, as in comments. No grep needed after it.
args: [\"NAME\"], [\"FILE:LINE:COL\"], [\"-k\", \"call\", \"NAME\", \"PATH\"]. Kinds: call, type, inherit (implementations and subclasses, also indirect), \
import, other, path. Also --no-tests. Names are matched, not types.";

pub const PACKAGE: &str = "\
The files of a package and what they import; without a name, all packages. args: [\"org.keycloak.models\"], or a directory, a Go import path, or a Rust module.";

pub const CODE: &str = "\
Find code by its shape, also over several lines. args: [\"foo($X, null)\"], [\"-t\", \"java\", \"catch ($E) { }\", \"PATH\"].
$X is one part of the syntax, $$$ any number. The pattern is a whole piece of code, with its closing brackets.";

pub const IDE: &str = "\
Work in a JetBrains IDE that runs on this machine: refactorings, inspections, tests, the debugger. args: [\"list\"] first, \
then [\"guide\", \"start\"] before you run code. download gets several gigabytes: only when the user wants it. \
Never answer an agreement, license, or trust dialog: ask the user.";
