//! What an agent reads before it uses a tool (specs/cli/search.md § MCP). A client sends these texts to the model with
//! each request, so they are short: when to use the tool, the arguments that matter most, and the limits. `--help` has
//! the rest.

/// The `instructions` of the MCP server.
const INSTRUCTIONS: &str = "\
redvig answers questions about the code of a whole Git repository from an index, which follows each change of the files \
by itself. For questions about names and code, use these tools rather than grep in a shell:
- refs: the uses of a name, such as callers and implementations, also indirect ones, each with the function around it and \
its lines, from the syntax tree: no need to open files to check. Its first line says when no other line of \
the repository has the word: then the answer is complete, and a search with grep adds nothing. Use it before a change or a rename.
- def: where a name is declared, also from a place in a file.
- symbols: declarations by a part of the name, a glob, or the beginnings of words.
- outline: the declarations of files with their lines, to read only the part you need.
- search: when you know no name: the places that best fit a description in English.
- code: code of a shape, such as `foo($X, null)`, also over several lines.
- package: the files and the imports of a package.
These know Java, Kotlin, C, C++, Go, Python, JavaScript, TypeScript, and Rust. For other files, and for text, comments, and \
strings, use rg: it takes the options of ripgrep.
Each tool takes `args`, a list of arguments. [\"--help\"] prints all options.
";

/// The `instructions` of the MCP server. An agent often wants several steps in one command, so they say how a shell calls redvig.
pub fn instructions() -> String {
    let launcher = crate::home::user_home_dir().ok().map(|h| h.join(crate::home::HOME_DIR).join("bin").join(if cfg!(windows) { "redvig.cmd" } else { "redvig" }));
    let program = launcher.filter(|l| l.is_file()).or_else(|| std::env::current_exe().ok());
    let Some(program) = program.as_deref().and_then(|p| p.to_str()) else { return INSTRUCTIONS.into() };
    format!("{INSTRUCTIONS}In a shell, for pipes and several steps at once, the same commands are: {program} refs NAME (more: --help)\n")
}

pub const RG: &str = "\
Search text in files with the options and the output of ripgrep, from an index: fast in large repositories.
args: [\"-n\", \"-t\", \"java\", \"some regex\", \"src\"]. No PCRE2. --include GLOB is -g GLOB, --exclude GLOB is -g !GLOB.";

pub const OUTLINE: &str = "\
List the declarations of source files, nested, with their lines and signatures. Shorter than reading a large file.
args: [\"FILE\", ...], or [\"FILE:120,340\", ...] for only the functions and types around these lines.";

pub const SYMBOLS: &str = "\
Find declarations by name in the whole repository, or below PATH. Prints the place, kind, qualified name, and signature.
args: [\"REGEX\"], [\"--glob\", \"*Provider\"], [\"--camel\", \"UsProv\"] for UserProvider, [\"-k\", \"class,interface\", \"REGEX\", \"PATH\"].
Use -k for kinds and -t for languages. Also -p PACKAGE, -i, --qualified. Line numbers always included (-n).";

pub const DEF: &str = "\
Find where a name is declared, in the whole repository or below PATH.
args: [\"NAME\", ...], [\"Type.member\"], or [\"FILE:LINE:COL\"] for the name at that place, by its imports and package.
Names are matched, not types: there can be more than one candidate, the most likely first.";

pub const REFS: &str = "\
Find every use of a name in the whole repository, or below PATH: each with its kind and the declaration that it is in, with its lines.
Then the other lines with the word: in macros, comments, strings, and documentation. So it needs no grep after it.
args: [\"NAME\", ...], [\"FILE:LINE:COL\"], [\"-k\", \"call\", \"NAME\", \"PATH\"]. Kinds: call, type, inherit (implementations and subclasses, direct or not), import, other, path.
With -k, the first line counts the uses of other kinds. Also --no-tests, -p PACKAGE, -t LANGUAGE, -g GLOB for files, and -e REGEX, --glob, or --camel for many names.
Names are matched, not types: another declaration of the same name has its uses here too.";

pub const PACKAGE: &str = "\
Without a name, list all packages. With one, the files of the package and what they import.
args: [\"NAME\", \"DIR\"], [\"org.keycloak.models\"], [\"--glob\", \"org.keycloak.**\"], or a directory, a Go import path, or a Rust module.";

pub const CODE: &str = "\
Find code by its shape, one call per pattern. White space, line breaks, and comments do not matter.
args: [\"foo($X, null)\"], [\"-t\", \"java\", \"catch ($E) { }\", \"PATH\"], [\"if err != nil { return $$$ }\"].
$NAME is one part of the syntax, and the same name twice is the same code twice; $_ is any one part; $$$ is any number of parts.
The pattern must be a whole piece of code, with its closing brackets. Also -g GLOB, and -l for file names only.";

pub const SEARCH: &str = "\
Find code by what it does, when you do not know a name: the 5 places that fit a description best, with their lines.
args: [\"remove expired user sessions\"], [\"-n\", \"10\", \"-t\", \"java\", \"retry a request after a timeout\", \"PATH\"].
Write the description in English, whatever language the user writes: other languages are not understood.
It is a choice, never all places: once you know a name, use refs or def.";

pub const IDE: &str = "\
Work in a JetBrains IDE that runs on this machine: refactorings, inspections, builds, tests, and the debugger, with its project model.
args: [\"list\"] for the IDEs and their projects, [\"guide\"] for articles with tested code, and
[\"run\", \"--project\", \"NAME\", \"-e\", \"println(project.name)\"] to run Kotlin in the IDE. Read [\"guide\", \"start\"] before the first run.
Also open, windows, screenshot, input, start, and install (the redvig plugin). download gets an IDE, several gigabytes: \
only when the user wants it.
Never answer an agreement, license, or trust dialog: ask the user.";
