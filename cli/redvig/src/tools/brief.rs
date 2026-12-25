//! What an agent reads before it uses a tool (specs/cli/search.md § MCP). A client sends these texts to the model with
//! each request, so they are short: when to use the tool, the arguments that matter most, and the limits. `--help` has
//! the rest.

/// The `instructions` of the MCP server.
const INSTRUCTIONS: &str = "\
redvig answers questions about the code of a whole Git repository from an index, which follows each change of the files \
by itself. For questions about names and code, use these tools rather than grep in a shell:
- refs: the uses of a name, such as callers and implementations, also indirect ones. Its first line says when no other line of \
the repository has the word: then the answer is complete, and a search with grep adds nothing. Use it before you change or rename something.
- def: where a name is declared, also from a place in a file.
- symbols: declarations by a part of the name, a glob, or the beginnings of words.
- outline: the declarations of a file with their lines, to read only the part you need.
- code: code of a shape, such as `foo($X, null)`, also over several lines.
- package: the files and the imports of a package.
These know Java, Kotlin, C, C++, Go, Python, JavaScript, TypeScript, and Rust. For other files, and for text, comments, and \
strings, use rg, grep, and find: they take the options of the shell commands.
Each tool takes `args`, a list of arguments. [\"--help\"] prints all options.
";

/// The `instructions` of the MCP server. An agent often wants several steps in one command, so they say how a shell calls redvig.
pub fn instructions() -> String {
    let launcher = crate::home::user_home_dir().ok().map(|h| h.join(crate::home::HOME_DIR).join("bin").join(if cfg!(windows) { "redvig.cmd" } else { "redvig" }));
    let program = launcher.filter(|l| l.is_file()).or_else(|| std::env::current_exe().ok());
    let Some(program) = program.as_deref().and_then(|p| p.to_str()) else { return INSTRUCTIONS.into() };
    format!("{INSTRUCTIONS}In a shell, for pipes and several steps at once, the same commands are: {program} refs NAME\n")
}

pub const RG: &str = "\
Search text in files with the options and the output of ripgrep, from an index: fast in large repositories.
args: [\"-n\", \"-t\", \"java\", \"some regex\", \"src\"]. No PCRE2. For the uses of a name in code, refs is more exact.";

pub const GREP: &str = "\
Search text in files with the options and the output of grep, from an index.
args: [\"-rn\", \"--include=*.c\", \"text\", \"src\"]. Searches cwd when no file is named, and directories without -r too. It skips ignored files; --no-ignore searches them too.";

pub const FIND: &str = "\
Find files and directories with the tests of find. Skips ignored files; --no-ignore finds them too. No -exec, no -delete.
args: [\"src\", \"-name\", \"*.proto\"]";

pub const LS: &str = "List a directory, ignored files too. Options: -a -l -h -d -t -S -r.";

pub const CAT: &str = "Print files. -n numbers the lines. For a part of a file use sed.";

pub const HEAD: &str = "Print the start of files: -n LINES or -c BYTES.";

pub const TAIL: &str = "Print the end of files: -n LINES, -n +FROM_LINE, or -c BYTES.";

pub const SED: &str = "Print chosen lines of files; it never edits. args: [\"-n\", \"100,150p\", \"FILE\"]";

pub const WC: &str = "Count lines, words, and bytes: -l -w -c -m.";

pub const OUTLINE: &str = "\
List the declarations of a source file, nested, with their lines and signatures. Shorter than reading a large file.
args: [\"FILE\"]";

pub const SYMBOLS: &str = "\
Find declarations by name in the whole repository, or below PATH. Prints the place, kind, qualified name, and signature.
args: [\"REGEX\"], [\"--glob\", \"*Provider\"], [\"--camel\", \"UsProv\"] for UserProvider, [\"-k\", \"class,interface\", \"REGEX\", \"PATH\"].
Also -p PACKAGE, -t LANGUAGE, -i, and --qualified.";

pub const DEF: &str = "\
Find where a name is declared, in the whole repository.
args: [\"NAME\"], [\"Type.member\"], or [\"FILE:LINE:COL\"] for the name at that place, by its imports and package.
Names are matched, not types: there can be more than one candidate, the most likely first.";

pub const REFS: &str = "\
Find every use of a name in the whole repository, or below PATH: each with its kind and the declaration that it is in.
Then the other lines with the word: in macros, comments, strings, and documentation. So it needs no grep after it.
args: [\"NAME\"], [\"FILE:LINE:COL\"], [\"-k\", \"call\", \"NAME\", \"PATH\"]. Kinds: call, type, inherit (implementations and subclasses, direct or not), import, other, path.
Also --no-tests, -p PACKAGE, -t LANGUAGE, and -e REGEX, --glob, or --camel for many names.
Names are matched, not types: another declaration of the same name has its uses here too.";

pub const PACKAGE: &str = "\
Without a name, list all packages. With one, the files of the package and what they import.
args: [\"org.keycloak.models\"], [\"--glob\", \"org.keycloak.**\"], or a directory, a Go import path, or a Rust module.";

pub const CODE: &str = "\
Find code by its shape. White space, line breaks, and comments do not matter.
args: [\"foo($X, null)\"], [\"-t\", \"java\", \"catch ($E) { }\", \"PATH\"], [\"if err != nil { return $$$ }\"].
$NAME is one part of the syntax, and the same name twice is the same code twice; $_ is any one part; $$$ is any number of parts.
The pattern must be a whole piece of code, with its closing brackets. Also -g GLOB, and -l for file names only.";

pub const INDEX: &str = "\
Show ([\"status\"]), build, or delete ([\"clear\"]) the index of a repository. Never required: searches keep it up to date.";

pub const IDE: &str = "\
Work in a JetBrains IDE that runs on this machine: refactorings, inspections, builds, tests, and the debugger, with its project model.
args: [\"list\"] for the IDEs and their projects, [\"guide\"] for articles with tested code, and
[\"run\", \"--project\", \"NAME\", \"-e\", \"println(project.name)\"] to run Kotlin in the IDE. Read [\"guide\", \"start\"] before the first run.
Also open, windows, screenshot, input, start, and install (the redvig plugin). download gets an IDE, several gigabytes: \
only when the user wants it.
Never answer an agreement, license, or trust dialog: ask the user.";
