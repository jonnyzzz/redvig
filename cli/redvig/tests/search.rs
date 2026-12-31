//! The search commands on real trees (specs/cli/search.md): the same output as
//! ripgrep and grep, with and without the index, after any change on the disk,
//! and the same over MCP.

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use serde_json::{Value, json};

/// A program that Bazel hands to the test, or `None` under plain cargo.
fn runfile(var: &str) -> Option<PathBuf> {
    let p = std::env::var(var).ok()?;
    let r = runfiles::Runfiles::create().expect("runfiles");
    let path = r.rlocation_from(&p, option_env!("REPOSITORY_NAME").expect("REPOSITORY_NAME")).expect("a runfile");
    assert!(path.exists(), "{} is missing", path.display());
    Some(path)
}

fn redvig() -> PathBuf {
    runfile("REDVIG_BIN").or_else(|| option_env!("CARGO_BIN_EXE_redvig").map(PathBuf::from)).expect("the redvig binary")
}

/// The pinned ripgrep, or the one in `RG_BIN` under plain cargo.
fn ripgrep() -> PathBuf {
    match std::env::var("RG_BIN") {
        Ok(p) if Path::new(&p).is_absolute() => p.into(),
        _ => runfile("RG_BIN").expect("RG_BIN: the ripgrep to compare with"),
    }
}

/// A repository and a home directory, deleted at the end.
struct Repo {
    base: PathBuf,
    root: PathBuf,
    /// `REDVIG_JOURNAL`.
    journal: &'static str,
}

impl Drop for Repo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}

impl Repo {
    fn new(name: &str) -> Repo {
        let base = std::env::temp_dir().join(format!("redvig-search-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("home")).unwrap();
        fs::create_dir_all(base.join("repo/.git/info")).unwrap();
        let base = if cfg!(windows) { base } else { fs::canonicalize(base).unwrap() };
        let repo = Repo { root: base.join("repo"), base, journal: "0" };
        repo.write(".git/HEAD", "ref: refs/heads/main\n");
        repo.write(".git/config", "needle in the git directory\n");
        repo.write(".gitignore", "*.log\n/build/\n.cache\n!.keep\n");
        repo.write("README.md", "# Title\nneedle one\nno newline at the end: needle");
        repo.write("src/main.rs", "fn main() {\n    let needle = 1;\n    foo(bar);\n}\n\n// NEEDLE\nfn after() {}\n");
        repo.write("src/lib.rs", "pub fn lib() {}\npub fn other() {}\n");
        repo.write("src/deep/a/b/c.txt", "haystack\nneedles\r\nneedle\r\n");
        repo.write("src/deep.txt", "sorted after deep/\nneedle\n");
        repo.write("src/unicode.txt", "Straße тест\nТЕСТ \u{212A}elvin\n");
        repo.write("empty.txt", "");
        repo.write("trace.log", "needle ignored\n");
        repo.write("build/out.txt", "needle ignored\n");
        repo.write(".hidden/file.txt", "needle hidden\n");
        repo.write(".keep", "needle in a hidden file that an ignore file wants\n");
        repo.write("nested/.gitignore", "secret.txt\n");
        repo.write("nested/secret.txt", "needle ignored\n");
        repo.write("nested/open.txt", "needle open\n");
        repo.write("-dash.txt", "needle dash\n");
        repo.write("with space.txt", "needle space\n");
        fs::write(repo.root.join("binary.bin"), b"needle\nmore\0needle after\nneedle\n").unwrap();
        let utf16: Vec<u8> = "\u{feff}needle wide\n".encode_utf16().flat_map(u16::to_le_bytes).collect();
        fs::write(repo.root.join("utf16.txt"), utf16).unwrap();
        repo
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn command(&self, program: &Path, dir: &str) -> Command {
        let mut c = Command::new(program);
        let home = self.base.join("home");
        c.current_dir(self.root.join(dir)).env("HOME", &home).env("USERPROFILE", &home);
        c.env_remove("XDG_CONFIG_HOME").env_remove("RIPGREP_CONFIG_PATH").env_remove("REDVIG_NO_INDEX");
        c.env("REDVIG_JOURNAL", self.journal);
        c.stdin(Stdio::null());
        c
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command(&redvig(), "").args(args).output().unwrap()
    }

    /// The output of a command that must succeed.
    fn ok(&self, args: &[&str]) -> String {
        let o = self.run(args);
        assert!(o.status.success(), "{args:?}: {o:?}");
        String::from_utf8(o.stdout).unwrap()
    }

    fn on_disk(&self, args: &[&str]) -> Output {
        self.command(&redvig(), "").env("REDVIG_NO_INDEX", "1").args(args).output().unwrap()
    }

    /// Checks one search against ripgrep, with the index and without it.
    fn same_as_ripgrep(&self, args: &[&str]) {
        let theirs = self.command(&ripgrep(), "").args(args).output().unwrap();
        let all = [&["rg"], args].concat();
        for (how, ours) in [("index", self.run(&all)), ("disk", self.on_disk(&all))] {
            assert_eq!(files_sorted(&theirs.stdout), files_sorted(&ours.stdout), "{args:?} ({how}) {ours:?}");
            assert_eq!(theirs.status.code(), ours.status.code(), "{args:?} ({how}) {ours:?}");
        }
    }
}

/// ripgrep prints files in any order: compares the lines as a sorted list, with
/// `/` in Windows paths.
fn files_sorted(out: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(out);
    let text = if cfg!(windows) { text.replace('\\', "/") } else { text.into_owned() };
    let mut lines: Vec<String> = text.split(['\n', '\0']).map(String::from).collect();
    lines.sort();
    lines
}

#[test]
fn rg_prints_what_ripgrep_prints() {
    let repo = Repo::new("rg");
    for args in [
        &["needle", "./"][..],
        &["-n", "needle", "./"],
        &["-n", "needle", "src"],
        &["-n", "needle", "src/main.rs"],
        &["-n", "needle", "src/main.rs", "README.md"],
        &["-n", "needle", "binary.bin"],
        &["-i", "needle", "./"],
        &["-S", "Needle", "./"],
        &["-w", "needle", "./"],
        &["-x", "needle", "./"],
        &["-v", "-n", "needle", "./"],
        &["-c", "needle", "./"],
        &["-c", "--include-zero", "needle", "./"],
        &["--count-matches", "e", "./"],
        &["-l", "needle", "./"],
        &["--files-without-match", "needle", "./"],
        &["-o", "-n", "need[a-z]*", "./"],
        &["-r", "<$1>", "n(e+)dle", "./"],
        &["-n", "-C1", "needle", "src/main.rs"],
        &["-n", "-A1", "-B2", "needle", "./"],
        &["--heading", "-n", "needle", "src"],
        &["--column", "needle", "./"],
        &["--vimgrep", "e", "src"],
        &["-b", "needle", "./"],
        &["-F", "foo(bar)", "./"],
        &["-e", "haystack", "-e", "lib", "./"],
        &["-U", r"\{\n\s+let", "./"],
        &["--hidden", "-g", "!.git", "-l", "needle", "./"],
        &["-uu", "-g", "!.git", "-l", "needle", "./"],
        &["--no-ignore", "-l", "needle", "./"],
        &["-a", "-n", "needle", "./"],
        &["-t", "rust", "needle", "./"],
        &["-T", "rust", "-l", "needle", "./"],
        &["-g", "*.md", "needle", "./"],
        &["-g", "!*.md", "-l", "needle", "./"],
        &["-g", "deep/**", "-l", "needle", "./"],
        &["--iglob", "readme*", "-l", "needle", "./"],
        &["-m1", "needle", "./"],
        &["-d", "1", "-l", "needle", "./"],
        &["-d", "2", "-l", "needle", "./"],
        &["-M", "10", "needle", "./"],
        &["--trim", "let", "./"],
        &["-0", "-l", "needle", "./"],
        &["-i", "straße|тест", "./"],
        &["-i", "kelvin", "./"],
        &["-q", "needle", "./"],
        &["absent", "./"],
        &["--files", "./"],
        &["--files", "--hidden", "-g", "!.git", "./"],
        &["--files", "-t", "rust", "./"],
        &["--passthru", "needle", "README.md"],
        &["needle", "./missing"],
        &["(", "./"],
        &["--", "-dash", "./"],
        &["^", "empty.txt"],
        &["$", "./"],
        &["", "./"],
    ] {
        repo.same_as_ripgrep(args);
    }
    // JSON, except for the timings.
    let events = |o: Output| {
        let lines = String::from_utf8(o.stdout).unwrap();
        let events = lines.lines().map(|l| serde_json::from_str::<Value>(l).unwrap());
        events.filter(|e| e["type"] == "match").map(|e| e.to_string()).collect::<std::collections::BTreeSet<_>>()
    };
    let args = ["--json", "needle", "src"];
    let theirs = events(repo.command(&ripgrep(), "").args(args).output().unwrap());
    if !cfg!(windows) {
        assert_eq!(theirs, events(repo.run(&["rg", "--json", "needle", "src"])));
    }
    assert!(!theirs.is_empty());
}

/// Every change on the disk shows in the next answer: compares with a run that
/// does not use the index.
#[test]
fn answers_follow_the_disk() {
    follow_the_disk(&Repo::new("fresh"));
}

/// The same when the change journal of macOS says what to compare, as it does in very large repositories.
#[cfg(target_os = "macos")]
#[test]
fn answers_follow_the_journal() {
    let mut repo = Repo::new("journal");
    repo.journal = "always";
    follow_the_disk(&repo);
    // Two directories change places: the journal names only the directories. The files keep their time stamps.
    repo.write("left/in/same.txt", "needle left\n");
    repo.write("right/in/same.txt", "needle right\n");
    std::thread::sleep(std::time::Duration::from_millis(100));
    repo.ok(&["rg", "-l", "needle"]);
    for _ in 0..2 {
        for (from, to) in [("left", "other"), ("right", "left"), ("other", "right")] {
            fs::rename(repo.root.join(from), repo.root.join(to)).unwrap();
        }
        let (index, disk) = (repo.run(&["rg", "needle", "left", "right"]), repo.on_disk(&["rg", "needle", "left", "right"]));
        assert_eq!(String::from_utf8_lossy(&index.stdout), String::from_utf8_lossy(&disk.stdout));
    }
    // An edit right before each query: none may come too late.
    for i in 0..40 {
        let file = format!("src/quick{}.txt", i % 7);
        repo.write(&file, &format!("quick number{i}\n"));
        assert_eq!(repo.ok(&["rg", "-l", &format!("number{i}$")]), format!("{file}\n"));
    }
    let store = fs::read_dir(repo.base.join("home/.redvig/index")).unwrap().next().unwrap().unwrap().path();
    let names: Vec<String> = fs::read_dir(&store).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    assert!(names.iter().any(|n| n == "seen"), "the journal was not used: {names:?}");
    assert!(!names.iter().any(|n| n.starts_with("mark")), "{names:?}");
    // What is damaged is not used.
    fs::write(store.join("seen"), "redvig-seen-1\n").unwrap();
    repo.write("src/quick0.txt", "after the damage\n");
    assert_eq!(repo.ok(&["rg", "-l", "after the damage"]), "src/quick0.txt\n");
}

/// The journal names a file that had two names by either of them, so a file can disappear or change without a word. An
/// answer must not show what is gone. The test moves the mark in the journal behind the change, as if nothing was said.
#[cfg(target_os = "macos")]
#[test]
fn answers_check_what_the_journal_left_out() {
    let store = |repo: &Repo| fs::read_dir(repo.base.join("home/.redvig/index")).unwrap().next().unwrap().unwrap().path().join("seen");
    let numbers = |seen: &Path| fs::read_to_string(seen).unwrap_or_else(|e| panic!("{}: {e}", seen.display())).split('\n').nth(3).unwrap().to_owned();
    let calls: [&[&str]; 14] = [
        &["rg", "-n", "gone_name"],
        &["rg", "-c", "gone_name"],
        &["rg", "--files-without-match", "other_name", "src"],
        &["rg", "--files", "src"],
        &["grep", "-rn", "gone_name", "."],
        &["find", "src"],
        &["code", "gone_name($X)"],
        &["refs", "gone_name"],
        &["def", "gone_name"],
        &["symbols", "gone_name"],
        &["refs", "comment_name"],
        &["package"],
        &["package", "src"],
        &["package", "--glob", "s*"],
    ];
    for (number, args) in calls.iter().enumerate() {
        let mut repo = Repo::new(&format!("journal-gap-{number}"));
        repo.journal = "always";
        for file in ["gone", "changed", "stays"] {
            repo.write(&format!("src/{file}.c"), &format!("int gone_name(int x) {{ return x; }}\nint {file}(void) {{ return gone_name(1); }}\n// comment_name\n"));
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
        for _ in 0..3 {
            repo.run(args);
        }
        fs::remove_file(repo.root.join("src/gone.c")).unwrap();
        repo.write("src/changed.c", "int first;\nint changed(void) { return gone_name(2); }\n");
        // Another repository, looked at now, has the present moment of the same journal.
        let mut later = Repo::new(&format!("journal-later-{number}"));
        later.journal = "always";
        std::thread::sleep(std::time::Duration::from_millis(50));
        for _ in 0..3 {
            later.ok(&["rg", "-l", "needle one"]);
        }
        let seen = store(&repo);
        let (mine, now) = (numbers(&seen), numbers(&store(&later)));
        let (mine_parts, now_parts): (Vec<&str>, Vec<&str>) = (mine.split(' ').collect(), now.split(' ').collect());
        let moved = [mine_parts[0], mine_parts[1], now_parts[2], mine_parts[3]].join(" ");
        fs::write(&seen, fs::read_to_string(&seen).unwrap().replace(&mine, &moved)).unwrap();
        for again in ["first", "again"] {
            let (index, disk) = (repo.run(args), repo.on_disk(args));
            assert_eq!(String::from_utf8_lossy(&index.stdout), String::from_utf8_lossy(&disk.stdout), "{args:?} {again}");
            assert_eq!(index.status.code(), disk.status.code(), "{args:?} {again}: {index:?}");
        }
    }
}

/// The journal names real paths. A home directory behind a link must not make each command wait for one that never comes.
#[cfg(target_os = "macos")]
#[test]
fn the_journal_answers_behind_a_link() {
    let repo = Repo::new("journal-link");
    std::os::unix::fs::symlink(repo.base.join("home"), repo.base.join("link")).unwrap();
    let run = || {
        let mut c = repo.command(&redvig(), "");
        let start = std::time::Instant::now();
        let o = c.env("REDVIG_JOURNAL", "always").env("HOME", repo.base.join("link")).args(["rg", "-l", "needle one"]).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&o.stdout), "README.md\n");
        start.elapsed()
    };
    let times: Vec<_> = (0..8).map(|_| run()).collect();
    // Without an answer of the journal, each but the first two takes 0.8 seconds.
    assert!(times.iter().skip(2).min().unwrap().as_millis() < 600, "{times:?}");
}

fn follow_the_disk(repo: &Repo) {
    let check = |what: &str| {
        // One directory first: it compares only itself with the disk, and must not rely on a query for all.
        for args in [
            &["rg", "-n", "needle", "src/new"][..],
            &["find", "src/new"],
            &["rg", "--files", "--hidden", "src/new/x", "src"],
            &["rg", "-n", "needle", "src"],
            &["rg", "-n", "needle", "many"],
            &["rg", "-n", "needle"],
            &["rg", "--files", "--hidden"],
            &["grep", "-rn", "needle", "."],
            &["find", "."],
        ] {
            let (index, disk) = (repo.run(args), repo.on_disk(args));
            assert_eq!(String::from_utf8_lossy(&index.stdout), String::from_utf8_lossy(&disk.stdout), "{what}: {args:?}");
            assert_eq!(index.status, disk.status, "{what}: {args:?}");
        }
    };
    check("new");
    repo.write("src/lib.rs", "needle now here\n");
    check("a changed file");
    assert!(repo.ok(&["rg", "needle now"]).contains("src/lib.rs"));
    // The same size, in the same moment.
    for i in 0..5 {
        repo.write("src/lib.rs", &format!("needle no{i} here\n"));
        assert_eq!(repo.ok(&["rg", "-c", &format!("no{i}")]), "src/lib.rs:1\n");
    }
    repo.write("src/new/x/y.txt", "needle in new directories\n");
    check("new directories");
    repo.write("src/new/x/z.log", "needle ignored\n");
    check("a new ignored file");
    repo.write("src/new/.keep", "needle wanted\n");
    check("a new hidden file that is wanted");
    for (rule, what) in [("x\n", "an ignore file above"), ("*.txt\n", "a changed ignore file above"), ("", "an empty one")] {
        repo.write("src/.gitignore", rule);
        check(what);
    }
    fs::remove_file(repo.root.join("src/.gitignore")).unwrap();
    check("a deleted ignore file above");
    repo.write(".ignore", "z.*\ny.txt\n");
    check("an ignore file at the top");
    fs::remove_file(repo.root.join(".ignore")).unwrap();
    check("none at the top");
    fs::remove_file(repo.root.join("src/new/x/y.txt")).unwrap();
    check("a deleted file in a directory");
    repo.write("src/new/x/y.txt", "needle again\n");
    fs::remove_file(repo.root.join("README.md")).unwrap();
    check("a deleted file");
    fs::rename(repo.root.join("src/deep"), repo.root.join("src/moved")).unwrap();
    check("a renamed directory");
    fs::remove_dir_all(repo.root.join("src/moved")).unwrap();
    check("a deleted directory");
    repo.write(".gitignore", "*.txt\n");
    check("a changed ignore file");
    fs::remove_file(repo.root.join(".gitignore")).unwrap();
    check("a deleted ignore file");
    repo.write(".git/info/exclude", "nested\n");
    check("changed excludes");
    fs::remove_file(repo.root.join("empty.txt")).unwrap();
    repo.write("empty.txt/now-a-directory", "needle\n");
    check("a file that became a directory");
    for i in 0..400 {
        repo.write(&format!("many/{i}.txt"), &format!("needle {i}\n"));
    }
    check("many files");
    assert_eq!(repo.ok(&["rg", "-l", "needle 399$"]), "many/399.txt\n");
    fs::remove_dir_all(repo.root.join("many")).unwrap();
    check("many deleted files");
}

/// A damaged or foreign index is replaced, never trusted.
#[test]
fn a_damaged_index_is_built_again() {
    let repo = Repo::new("damaged");
    let expected = repo.ok(&["rg", "-n", "needle"]);
    let store = fs::read_dir(repo.base.join("home/.redvig/index")).unwrap().next().unwrap().unwrap().path();
    let files = |ext: &str| -> Vec<PathBuf> {
        let all = fs::read_dir(&store).unwrap().map(|e| e.unwrap().path());
        all.filter(|p| p.extension().is_some_and(|e| e == ext)).collect()
    };
    for ext in ["manifest", "shard"] {
        for file in files(ext) {
            fs::write(file, "junk").unwrap();
        }
        assert_eq!(repo.ok(&["rg", "-n", "needle"]), expected, "{ext}");
        assert_eq!(files("manifest").len(), 1, "{ext}");
    }
    // The sources in it are for the owner only.
    #[cfg(unix)]
    for dir in [&store, store.parent().unwrap()] {
        assert_eq!(std::os::unix::fs::MetadataExt::mode(&fs::metadata(dir).unwrap()) & 0o777, 0o700);
    }
    // The index of a repository that is gone goes with the next new index.
    let other = repo.base.join("other");
    fs::create_dir_all(other.join(".git")).unwrap();
    repo.ok(&["index", other.to_str().unwrap()]);
    let count = || fs::read_dir(store.parent().unwrap()).unwrap().count();
    assert_eq!(count(), 2);
    fs::remove_dir_all(&other).unwrap();
    // However a repository is named, it has one index.
    assert_eq!(repo.ok(&["index", "clear"]), "deleted\n");
    for path in ["", ".", "./", "src/", "src/.."] {
        repo.ok(&["index", path]);
        repo.ok(&["rg", "-l", "needle", "src/"]);
        assert_eq!(count(), 1, "{path:?}");
    }
    fs::write(store.join("current"), "nothing").unwrap();
    assert_eq!(repo.ok(&["rg", "-n", "needle"]), expected);
    assert_eq!(repo.ok(&["index", "clear"]), "deleted\n");
    let left: Vec<_> = fs::read_dir(&store).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert!(left.iter().all(|n| n == "lock" || n == "root"), "{left:?}");
    assert_eq!(repo.ok(&["index", "clear"]), "there was no index\n");
    assert_eq!(repo.ok(&["rg", "-n", "needle"]), expected);
}

/// While another process builds, `index clear` waits, so that the build cannot publish what
/// was just deleted.
#[test]
fn clear_waits_for_a_build() {
    let repo = Repo::new("clear");
    let expected = repo.ok(&["rg", "-n", "needle"]);
    let store = fs::read_dir(repo.base.join("home/.redvig/index")).unwrap().next().unwrap().unwrap().path();
    let lock = fs::File::options().write(true).open(store.join("lock")).unwrap();
    lock.lock().unwrap();
    std::thread::scope(|s| {
        let clear = s.spawn(|| repo.ok(&["index", "clear"]));
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(!clear.is_finished() && store.join("current").exists());
        lock.unlock().unwrap();
        assert_eq!(clear.join().unwrap(), "deleted\n");
    });
    assert!(!store.join("current").exists());
    assert_eq!(repo.ok(&["rg", "-n", "needle"]), expected);
}

/// A full disk is an error, but a reader that has enough is not.
#[cfg(target_os = "linux")]
#[test]
fn output_that_cannot_be_written_is_an_error() {
    let repo = Repo::new("full");
    let full = fs::File::options().write(true).open("/dev/full").unwrap();
    let out = repo.command(&redvig(), "").args(["cat", "README.md"]).stdout(full).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("cannot write the output"));
}

#[test]
fn many_processes_share_one_index() {
    let repo = Repo::new("parallel");
    for i in 0..500 {
        repo.write(&format!("d{}/{i}.txt", i % 20), &format!("needle {i}\n"));
    }
    let expected = repo.on_disk(&["rg", "-c", "needle"]).stdout;
    std::thread::scope(|s| {
        for n in 0..8 {
            let (repo, expected) = (&repo, &expected);
            s.spawn(move || {
                for i in 0..4 {
                    if n == 0 {
                        repo.write(&format!("other/{i}.txt"), &"x".repeat(1000));
                    }
                    assert_eq!(&repo.run(&["rg", "-c", "needle"]).stdout, expected);
                }
            });
        }
    });
}

/// The standard commands of the system, where it has them.
#[cfg(unix)]
#[test]
fn the_same_as_the_system_tools() {
    let repo = Repo::new("system");
    let numbers: String = (1..=300).map(|i| format!("line {i}\n")).collect();
    repo.write("numbers.txt", &numbers);
    // No binary, hidden, or ignored files here: there the commands differ on purpose.
    let files = ["README.md", "src/main.rs", "src/lib.rs", "numbers.txt"];
    let mut cases: Vec<Vec<&str>> = [
        &["grep", "-n", "needle"][..],
        &["grep", "-c", "e"],
        &["grep", "-l", "needle"],
        &["grep", "-L", "needle"],
        &["grep", "-v", "-n", "e"],
        &["grep", "-i", "-w", "needle"],
        &["grep", "-h", "-o", "fn [a-z]*"],
        &["grep", "-n", r"fn \(main\|lib\)"],
        &["grep", "-n", "main()"],
        &["grep", "-E", "-n", "(main|lib)\\(\\)"],
        &["grep", "-E", "^line [0-9]{3}$"],
        &["grep", "-F", "-e", "main", "-e", "lib()"],
        &["grep", "-n", "-A1", "-B1", "let"],
        &["grep", "-n", "-1", "let"],
        &["grep", "-m", "2", "-n", "e"],
        &["grep", "[[:upper:]]"],
        &["grep", "absent"],
        &["head", "-n", "3"],
        &["head", "-2"],
        &["head", "-c", "7"],
        &["tail", "-n", "3"],
        &["tail", "-n", "+4"],
        &["tail", "-c", "9"],
        &["cat"],
        &["sed", "-n", "2,3p"],
        &["sed", "-n", "/main/,/}/p"],
        &["sed", "-n", "$p"],
        &["sed", "-n", "2p;4p"],
        &["sed", "-n", "/line/!p"],
        &["sed", "3q"],
        &["sed", "2,299d"],
    ]
    .iter()
    .map(|c| [c, &files[..]].concat())
    .collect();
    cases.extend(files.iter().flat_map(|f| [vec!["tail", "-n", "1", f], vec!["cat", "-n", f], vec!["sed", "-n", "10,20p", f], vec!["grep", "e", f]]));
    cases.push(vec!["find", "src"]);
    cases.push(vec!["find", "src", "-name", "*.rs"]);
    cases.push(vec!["find", "src", "nested", "-type", "f", "!", "-name", "*.txt"]);
    cases.push(vec!["find", "src", "-maxdepth", "1", "-type", "d"]);
    cases.push(vec!["find", "src", "-mindepth", "2", "-name", "*.txt"]);
    cases.push(vec!["find", "src", "-path", "*/deep/*", "-prune", "-o", "-type", "f", "-print"]);
    cases.push(vec!["find", "src", "(", "-name", "*.rs", "-o", "-name", "c.*", ")", "-type", "f"]);
    cases.push(vec!["find", "src", "-size", "+1", "-o", "-empty"]);
    cases.push(vec!["ls", "src"]);
    cases.push(vec!["ls", "-r", "src"]);
    for case in &cases {
        let theirs = repo.command(Path::new(case[0]), "").env("LC_ALL", "C").args(&case[1..]).output().unwrap();
        let ours = repo.run(case);
        let (theirs_out, ours_out) = if case[0] == "find" {
            // `find` prints in the order of the directory.
            (files_sorted(&theirs.stdout), files_sorted(&ours.stdout))
        } else {
            // BSD `sed` ends the last line even where the file does not.
            let text = |o: &Output| {
                let s = String::from_utf8_lossy(&o.stdout).into_owned();
                vec![if case[0] == "sed" { s.trim_end_matches('\n').into() } else { s }]
            };
            (text(&theirs), text(&ours))
        };
        assert_eq!(theirs_out, ours_out, "{case:?}");
        // BSD and GNU `grep -L` disagree on the exit code.
        if !case.contains(&"-L") {
            assert_eq!(theirs.status.code(), ours.status.code(), "{case:?}");
        }
    }
    // Column widths differ between systems.
    let counts = |o: Output| String::from_utf8(o.stdout).unwrap().split_whitespace().map(String::from).collect::<Vec<_>>();
    let wc = [&["wc"], &files[..]].concat();
    assert_eq!(counts(repo.command(Path::new("wc"), "").args(files).output().unwrap()), counts(repo.run(&wc)));
}

#[test]
fn grep_reads_directories_and_streams() {
    let repo = Repo::new("grep");
    assert_eq!(repo.ok(&["grep", "-rl", "--include=*.rs", "needle", "."]), "./src/main.rs\n");
    // Without a path there is no prefix; hidden files are searched, ignored ones and .git are not.
    let list = repo.ok(&["grep", "-rl", "needle"]);
    assert!(list.contains(".hidden/file.txt\n") && !list.contains("log") && !list.contains(".git/"), "{list}");
    let all = repo.ok(&["grep", "-rl", "--no-ignore", "needle"]);
    assert!(all.contains("trace.log\n") && all.contains(".git/config\n") && all.contains("build/out.txt\n"), "{all}");
    let some = repo.ok(&["grep", "-rl", "--exclude-dir=src", "--exclude", "*.txt", "needle"]);
    assert_eq!(some, ".keep\nREADME.md\n");
    // A directory without -r, an option that does not exist, and a pattern that cannot be.
    for args in [&["grep", "needle", "src"][..], &["grep", "--nonsense", "x", "README.md"], &["grep", r"\(a\)\1", "README.md"], &["rg", "-P", "x"]] {
        let o = repo.run(args);
        assert_eq!((o.status.code(), o.stdout.len()), (Some(2), 0), "{args:?}: {o:?}");
        assert!(!o.stderr.is_empty(), "{args:?}");
    }
    for (args, expected) in [
        (&["grep", "-n", "b"][..], "2:b\n"),
        (&["rg", "-n", "b", "-"], "2:b\n"),
        (&["head", "-n1"], "a\n"),
        (&["tail", "-n1"], "c\n"),
        (&["wc", "-l"], "      3\n"),
        (&["sed", "-n", "2p"], "b\n"),
    ] {
        let mut child =
            repo.command(&redvig(), "").args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        child.stdin.take().unwrap().write_all(b"a\nb\nc\n").unwrap();
        assert_eq!(String::from_utf8(child.wait_with_output().unwrap().stdout).unwrap(), expected, "{args:?}");
    }
}

/// Nothing that these commands accept changes a file.
#[test]
fn commands_only_read() {
    let repo = Repo::new("read-only");
    let snapshot = || {
        let mut all = BTreeMap::new();
        let mut dirs = vec![repo.root.clone()];
        while let Some(d) = dirs.pop() {
            for e in fs::read_dir(d).unwrap().map(|e| e.unwrap().path()) {
                if e.is_dir() { dirs.push(e) } else { drop(all.insert(e.clone(), fs::read(e).unwrap())) }
            }
        }
        all
    };
    let before = snapshot();
    for args in [
        &["sed", "-i", "s/needle/x/", "README.md"][..],
        &["sed", "s/needle/x/w out.txt", "README.md"],
        &["sed", "-n", "w out.txt", "README.md"],
        &["find", ".", "-delete"],
        &["find", ".", "-name", "*.md", "-exec", "rm", "{}", ";"],
        &["find", ".", "-fprint", "out.txt"],
    ] {
        assert_eq!(repo.run(args).status.code(), Some(2), "{args:?}");
    }
    assert!(before == snapshot());
}

/// The same command gives the same text over MCP; a changed file shows in a
/// server that already has the index open.
#[test]
fn mcp_runs_the_same_commands() {
    let repo = Repo::new("mcp");
    repo.write("long.txt", &"a long line of text\n".repeat(20_000));
    let mut child =
        repo.command(&redvig(), "").arg("mcp").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut id = 0;
    let mut request = |method: &str, params: Value| -> Value {
        id += 1;
        writeln!(stdin, "{}", json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })).unwrap();
        let answer: Value = serde_json::from_str(&stdout.next().unwrap().unwrap()).unwrap();
        assert_eq!(answer["id"], id);
        answer
    };
    let hello = request("initialize", json!({ "protocolVersion": "2025-11-25" }));
    let list = request("tools/list", json!({}));
    let instructions = hello["result"]["instructions"].as_str().unwrap();
    // The model reads both with each request.
    assert!(instructions.len() < 1_500, "{}", instructions.len());
    assert!(list["result"]["tools"].to_string().len() < 6_500, "{}", list["result"]["tools"].to_string().len());
    let names: Vec<&str> = list["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["rg", "outline", "symbols", "def", "refs", "package", "code", "ide"]);
    for name in names {
        assert!(repo.ok(&[name, "--help"]).contains("Usage:"), "{name}");
        assert!(instructions.contains(name) || name == "ide", "{name}");
    }

    // The commands that are not in the list answer too: a client may have the names from an earlier version.
    let mut call = |args: &[&str], dir: &str| {
        let cwd = repo.root.join(dir);
        let r = request("tools/call", json!({ "name": args[0], "arguments": { "args": &args[1..], "cwd": cwd } }));
        let r = &r["result"];
        (r["content"][0]["text"].as_str().unwrap().to_string(), r["isError"].as_bool().unwrap())
    };
    for args in [
        &["rg", "-n", "needle"][..],
        &["grep", "-rn", "needle", "."],
        &["find", ".", "-name", "*.rs"],
        &["ls", "-a"],
        &["cat", "README.md"],
        &["head", "-n", "1", "README.md"],
        &["tail", "-n", "1", "src/lib.rs"],
        &["sed", "-n", "2,3p", "src/main.rs"],
        &["wc", "-l", "README.md"],
        &["refs", "--help"],
        &["ide", "guide"],
        &["ide", "guide", "rename"],
    ] {
        assert_eq!(call(args, ""), (repo.ok(args), false), "{args:?}");
    }
    assert!(call(&["rg", "-n", "needle"], "src").0.starts_with("deep/a/b/c.txt:2:needles"));
    repo.write("src/lib.rs", "a fresh needle\n");
    assert_eq!(call(&["rg", "fresh"], "").0, "src/lib.rs:a fresh needle\n");
    assert_eq!(call(&["rg", "absent"], ""), ("(no matches)".into(), false));
    // Without a standard input, a grep that forgets -r means the directory.
    let named = repo.ok(&["grep", "-rn", "needle", "src", "README.md"]);
    for (args, dir, expected) in [
        (&["grep", "-n", "needle"][..], "", repo.ok(&["grep", "-rn", "needle"])),
        (&["grep", "-n", "needle", "src", "README.md"], "", named),
        (&["grep", "-n", "fresh", "src/lib.rs"], "", "1:a fresh needle\n".into()),
        (&["grep", "-n", "fresh"], "src", "lib.rs:1:a fresh needle\n".into()),
        (&["grep", "absent"], "", "(no matches)".into()),
    ] {
        assert_eq!(call(args, dir), (expected, false), "{args:?} in {dir:?}");
    }
    assert!(call(&["grep", "needle", "-"], "").1);
    assert!(call(&["rg", "needle", "missing"], "").1);
    assert!(call(&["ide", "guide", "missing"], "").1);
    assert!(call(&["cat"], "").1, "a call has no standard input");
    let (text, failed) = call(&["cat", "long.txt"], "");
    assert!(!failed && text.len() <= 60_000 && text.contains("[output cut at 60000 bytes"));
    // One text in place of a list: words with quotes, a list as JSON, and a pattern with a space.
    let mut line = |name: &str, args: &str| request("tools/call", json!({ "name": name, "arguments": { "args": args } }))["result"]["content"][0]["text"].as_str().unwrap().to_owned();
    assert_eq!(line("grep", "-n 'a fresh' src/lib.rs"), "1:a fresh needle\n");
    assert_eq!(line("grep", r#"["-n", "fresh", "src/lib.rs"]"#), "1:a fresh needle\n");
    assert_eq!(line("rg", "a fresh"), "src/lib.rs:a fresh needle\n");
    for (name, arguments) in [("rm", json!({})), ("rg", json!({ "args": 1 })), ("find", json!({ "args": "'src" })), ("rg", json!({ "args": [], "cwd": "relative" }))] {
        assert_eq!(request("tools/call", json!({ "name": name, "arguments": arguments }))["error"]["code"], -32602);
    }
    drop(stdin);
    assert!(child.wait().unwrap().success());
}

/// A new worktree takes from the index of another one what is the same, and nothing else.
#[cfg(unix)]
#[test]
fn a_worktree_shares_the_index() {
    use std::os::unix::fs::MetadataExt;
    let repo = Repo::new("worktree");
    // Several shards: one with a difference, others without.
    for i in 0..48 {
        repo.write(&format!("big/{i:02}.rs"), &format!("fn big{i}() {{}}\n{}", "// needle in much text\n".repeat(50_000)));
    }
    assert!(repo.ok(&["def", "big3"]).contains("big/03.rs"));
    let copy = |name: &str| {
        let to = Repo { base: repo.base.clone(), root: repo.base.join(name), journal: "0" };
        assert!(Command::new("cp").arg("-R").arg(&repo.root).arg(&to.root).status().unwrap().success());
        fs::remove_dir_all(to.root.join(".git")).unwrap();
        repo.write(&format!(".git/worktrees/{name}/commondir"), "../..\n");
        to.write(".git", &format!("gitdir: {}\n", repo.root.join(".git/worktrees").join(name).display()));
        // Files written a moment ago count as changed, and enough of them renew the index.
        std::thread::sleep(std::time::Duration::from_millis(100));
        std::mem::ManuallyDrop::new(to)
    };
    let links = |name: &str, extension: &str| {
        let indexes = fs::read_dir(repo.base.join("home/.redvig/index")).unwrap().flatten().map(|e| e.path());
        let store = indexes.into_iter().find(|p| p.file_name().unwrap().to_str().unwrap().starts_with(&format!("{name}-"))).unwrap();
        let files = fs::read_dir(store).unwrap().flatten().map(|e| e.path());
        let files: Vec<_> = files.filter(|p| p.extension().is_some_and(|e| e == extension)).collect();
        (files.iter().filter(|p| fs::metadata(p).unwrap().nlink() > 1).count(), files.len())
    };
    let same = |tree: &Repo| {
        for args in [&["rg", "-c", "needle"][..], &["rg", "--files", "--hidden"], &["def", "big3"], &["def", "changed"], &["refs", "foo"]] {
            let (index, disk) = (tree.run(args), tree.on_disk(args));
            assert_eq!(String::from_utf8_lossy(&index.stdout), String::from_utf8_lossy(&disk.stdout), "{args:?}");
        }
    };
    let equal = copy("equal");
    same(&equal);
    let (shared, all) = links("equal", "shard");
    assert!(shared == all && all > 2, "{shared} of {all}");
    assert_eq!(links("equal", "symbols"), (all, all));

    // The same size and another content, and a new file.
    let other = copy("other");
    let text = fs::read_to_string(other.root.join("big/05.rs")).unwrap();
    other.write("big/05.rs", &text.replacen("needle", "noodle", 1));
    other.write("src/new.rs", "fn changed() { foo() }\n");
    same(&other);
    assert_eq!(other.ok(&["rg", "-l", "noodle"]), "big/05.rs\n");
    let (shared, all) = links("other", "shard");
    assert!(shared > 0 && shared < all, "{shared} of {all}");

    // Much changes, as when another branch is checked out: the symbols of the other files are kept, and stay right.
    let symbols = |tree: &Repo| {
        for args in [&["symbols", "."][..], &["symbols", "-k", "function", "^changed"], &["refs", "foo"], &["refs", "changed"], &["def", "big3"]] {
            let (index, disk) = (tree.run(args), tree.on_disk(args));
            assert_eq!(String::from_utf8_lossy(&index.stdout), String::from_utf8_lossy(&disk.stdout), "{args:?}");
        }
    };
    for round in 0..3 {
        for i in 0..300 {
            other.write(&format!("src/m{}/{i}.rs", i % 7), &format!("fn changed{round}_{i}() {{ changed(); foo() }}\n"));
        }
        fs::remove_file(other.root.join(format!("big/1{round}.rs"))).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(50));
        // Without symbols in between, what was left for them is passed on.
        if round != 1 {
            symbols(&other);
        } else {
            other.ok(&["rg", "-c", "changed"]);
        }
    }

    // Each index is on its own: neither a change nor a deletion reaches the other.
    repo.write("src/lib.rs", "pub fn changed() {}\n");
    same(&repo);
    repo.ok(&["index", "clear"]);
    same(&equal);
    same(&other);
}

#[test]
fn include_and_exclude_are_file_globs() {
    let repo = Repo::new("includes");
    repo.write("src/Main.java", "needle\n");
    repo.write("src/MainTest.java", "needle\n");
    let expected = repo.ok(&["rg", "-l", "needle", "-g", "*.java", "-g", "*.rs", "-g", "!*Test.java"]);
    assert!(expected.contains("src/Main.java") && expected.contains("src/main.rs") && !expected.contains("MainTest"));
    for args in [
        ["rg", "-l", "needle", "--include=*.java", "--include", "*.rs", "--exclude=*Test.java"],
        ["rg", "--include=*.java", "--include=*.rs", "--exclude", "*Test.java", "-l", "needle"],
    ] {
        assert_eq!(repo.ok(&args), expected);
        assert_eq!(repo.on_disk(&args).stdout, expected.as_bytes());
    }
    repo.same_as_ripgrep(&["-rn", "needle", "src/main.rs"]);
}
