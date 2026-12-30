//! `redvig ide download`: an IDE from JetBrains' own servers, unpacked and
//! otherwise untouched (specs/intellij/plugin.md, § Getting an IDE).

use std::ffi::OsString;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;
use sha2::{Digest, Sha256};

use super::installed::{self, Installed};
use crate::home::HOME_DIR;
use crate::tools::{Io, text};
use crate::updater;

const DIR: &str = "ides";
const MAX_REDIRECTS: usize = 5;
/// The longest that a tool may take. `hdiutil` can wait forever for a macOS that is stuck.
const LIMIT: Duration = Duration::from_secs(600);

pub struct Product {
    /// What the user types.
    slug: &'static str,
    name: &'static str,
    /// In `product-info.json`.
    pub code: &'static str,
    /// In the release feed.
    feed: &'static str,
}

const fn product(slug: &'static str, name: &'static str, code: &'static str, feed: &'static str) -> Product {
    Product { slug, name, code, feed }
}

const PRODUCTS: &[Product] = &[
    product("idea", "IntelliJ IDEA", "IU", "IIU"),
    product("pycharm", "PyCharm", "PY", "PCP"),
    product("webstorm", "WebStorm", "WS", "WS"),
    product("goland", "GoLand", "GO", "GO"),
    product("rider", "Rider", "RD", "RD"),
    product("clion", "CLion", "CL", "CL"),
    product("phpstorm", "PhpStorm", "PS", "PS"),
    product("rubymine", "RubyMine", "RM", "RM"),
    product("datagrip", "DataGrip", "DB", "DG"),
    product("rustrover", "RustRover", "RR", "RR"),
    product("dataspell", "DataSpell", "DS", "DS"),
];

/// A product name without case, spaces, and dashes.
pub fn plain(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

pub fn find_product(name: &str) -> Option<&'static Product> {
    let name = plain(name);
    PRODUCTS.iter().find(|p| p.slug == name || plain(p.name) == name || plain(p.code) == name)
}

/// Where IDEs come from. Only the fixture build can change it.
struct Source {
    feed: String,
    /// How the links in the feed must begin.
    files: String,
    /// How the host of every request must end.
    hosts: String,
    ca: Option<PathBuf>,
}

impl Source {
    #[cfg(not(feature = "update-fixture"))]
    fn load() -> Self {
        Source {
            feed: "https://data.services.jetbrains.com/products/releases".into(),
            files: "https://download.jetbrains.com/".into(),
            // The files redirect to download-cdn.jetbrains.com.
            hosts: ".jetbrains.com".into(),
            ca: None,
        }
    }

    #[cfg(feature = "update-fixture")]
    fn load() -> Self {
        let host = std::env::var("REDVIG_TEST_IDE_HOST").unwrap_or_default();
        Source {
            feed: format!("https://{host}/products/releases"),
            files: format!("https://{host}/"),
            hosts: host,
            ca: std::env::var_os("REDVIG_TEST_IDE_CA").map(PathBuf::from),
        }
    }

    fn check(&self, url: &str) -> Result<(), String> {
        let host = url.strip_prefix("https://").unwrap_or_default().split(['/', '?', '#']).next().unwrap_or_default();
        let clean = host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':'));
        if clean && !self.hosts.is_empty() && host.ends_with(&self.hosts) {
            return Ok(());
        }
        Err(format!("refused to download from {}: not a JetBrains server", if host.is_empty() { url } else { host }))
    }

    /// Follows redirects itself, so that it sees every host before asking it.
    /// `progress` gets the size so far, and stops the download with `false`.
    fn get(&self, url: &str, to: &Path, max: u64, progress: &mut dyn FnMut(u64) -> bool) -> Result<(), String> {
        let mut at = url.to_string();
        for _ in 0..=MAX_REDIRECTS {
            self.check(&at)?;
            let answer = self.request(&at, to, max, progress).map_err(|e| format!("cannot download {url}: {e}"))?;
            match answer.split_once(' ').unwrap_or((&answer, "")) {
                // With --retry, curl 8.14 (macOS 27.3) reports success when it stops at --max-filesize.
                ("200", _) if fs::metadata(to).map_or(0, |m| m.len()) == 0 => {
                    return Err(format!("cannot download {url}: it is empty, or larger than the {max} bytes expected"));
                }
                ("200", _) => return Ok(()),
                ("301" | "302" | "303" | "307" | "308", next) => at = next.to_string(),
                _ => return Err(format!("cannot download {url}: unexpected answer {answer}")),
            }
        }
        Err(format!("cannot download {url}: too many redirects"))
    }

    /// One request with the system's `curl`, as the updater does. Returns the status and the redirect.
    fn request(&self, url: &str, to: &Path, max: u64, progress: &mut dyn FnMut(u64) -> bool) -> Result<String, String> {
        let mut command = system("curl");
        // -q comes first: it ignores the user's .curlrc.
        command.args(["-q", "-fsS", "--globoff", "--proto", "=https", "--retry", "3", "--connect-timeout", "30"]);
        // No limit for the whole download, only for one that stands still.
        command.args(["--speed-limit", "1000", "--speed-time", "60", "--max-filesize", &max.to_string()]);
        if let Some(ca) = &self.ca {
            command.arg("--cacert").arg(ca);
        }
        command.args(["-w", "%{http_code} %{redirect_url}", "-o"]).arg(to).arg(url);
        let started = command.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn();
        let mut child = started.map_err(|e| format!("cannot run curl, which this needs: {e}"))?;
        while child.try_wait().map_err(|e| e.to_string())?.is_none() {
            std::thread::sleep(Duration::from_millis(100));
            if !progress(fs::metadata(to).map_or(0, |m| m.len())) {
                let _ = child.kill();
                let _ = child.wait();
                return Err("cancelled".into());
            }
        }
        output(child.wait_with_output())
    }
}

/// A tool of the system, with the updater's clean environment.
fn system(name: &str) -> Command {
    #[cfg(windows)]
    let mut command = Command::new(updater::system_dir().join(format!("{name}.exe")));
    #[cfg(not(windows))]
    let mut command = Command::new(name);
    command.env_clear().envs(updater::clean_env()).stdin(Stdio::null());
    command
}

/// What a tool printed, or why it failed.
pub fn output(done: std::io::Result<std::process::Output>) -> Result<String, String> {
    let done = done.map_err(|e| e.to_string())?;
    if done.status.success() {
        return Ok(String::from_utf8_lossy(&done.stdout).trim().to_string());
    }
    let why = String::from_utf8_lossy(&done.stderr);
    Err(format!("{} ({})", why.trim().lines().last().unwrap_or("it failed"), done.status))
}

fn run(command: &mut Command) -> Result<String, String> {
    run_within(command, LIMIT)
}

/// For tools that print little: nobody reads the pipes before the end.
fn run_within(command: &mut Command, limit: Duration) -> Result<String, String> {
    let name = Path::new(command.get_program()).display().to_string();
    let named = |e: String| format!("{name}: {e}");
    let mut child =
        command.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| named(e.to_string()))?;
    let end = Instant::now() + limit;
    while child.try_wait().map_err(|e| named(e.to_string()))?.is_none() {
        if Instant::now() >= end {
            let _ = child.kill();
            let _ = child.wait();
            return Err(named(format!("no answer after {} s", limit.as_secs())));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    output(child.wait_with_output()).map_err(named)
}

/// The key of this platform's archive in the feed, and how its name ends.
fn platform() -> (&'static str, &'static str) {
    let arm = cfg!(target_arch = "aarch64");
    if cfg!(target_os = "macos") {
        (if arm { "macM1" } else { "mac" }, ".dmg")
    } else if cfg!(windows) {
        (if arm { "windowsZipARM64" } else { "windowsZip" }, ".zip")
    } else {
        (if arm { "linuxARM64" } else { "linux" }, ".tar.gz")
    }
}

#[derive(Debug)]
struct Release {
    version: String,
    build: String,
    link: String,
    checksum: String,
    size: u64,
}

impl Release {
    /// The newest release in the feed's answer for one product.
    fn parse(feed: &[u8], source: &Source, (key, end): (&str, &str)) -> Result<Self, String> {
        let bad = |what: &str| format!("JetBrains' release feed has no {what}");
        let feed: Value = serde_json::from_slice(feed).map_err(|e| format!("JetBrains' release feed: {e}"))?;
        let release = feed.as_object().and_then(|f| f.values().next()).and_then(|r| r.get(0));
        let release = release.ok_or_else(|| bad("release of this product"))?;
        let text = |pointer: &str| release.pointer(pointer).and_then(Value::as_str).map(str::to_string);
        let file = |field: &str| format!("/downloads/{key}/{field}");
        let link = text(&file("link")).filter(|l| l.ends_with(end)).ok_or_else(|| {
            format!("JetBrains offers no {end} of this product for this platform; see https://www.jetbrains.com/ides/")
        })?;
        let checksum = text(&file("checksumLink")).ok_or_else(|| bad("checksum"))?;
        if let Some(other) = [&link, &checksum].into_iter().find(|l| !l.starts_with(&source.files)) {
            return Err(format!("refused {other}: not from {}", source.files));
        }
        // The build becomes a directory name.
        let number = |b: &String| !b.is_empty() && b.split('.').all(|n| n.parse::<u32>().is_ok());
        Ok(Release {
            version: text("/version").ok_or_else(|| bad("version"))?,
            build: text("/build").filter(number).ok_or_else(|| bad("build number"))?,
            size: release.pointer(&file("size")).and_then(Value::as_u64).filter(|s| *s > 0).ok_or_else(|| bad("size"))?,
            link,
            checksum,
        })
    }

    /// The archive, and the IDE next to it, which is up to three times as big.
    fn space(&self) -> u64 {
        self.size.saturating_mul(4).saturating_add(1_000_000_000)
    }
}

/// The hash in a `.sha256` file: `<hash> *<name>`.
fn parse_checksum(file: &str) -> Option<String> {
    let hash = file.split_whitespace().next()?;
    (hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit())).then(|| hash.to_ascii_lowercase())
}

fn sha256(file: &Path) -> std::io::Result<String> {
    let (mut file, mut hash, mut buffer) = (fs::File::open(file)?, Sha256::new(), vec![0; 1 << 20]);
    loop {
        match file.read(&mut buffer)? {
            0 => return Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect()),
            n => hash.update(&buffer[..n]),
        }
    }
}

fn gb(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / 1e9)
}

#[cfg(unix)]
fn free_space(dir: &Path) -> Result<u64, String> {
    let table = run(system("df").arg("-Pk").arg(dir))?;
    parse_df(&table).ok_or_else(|| format!("cannot read the free disk space of {}", dir.display()))
}

/// The number before the capacity: names around the columns may have spaces.
#[cfg(unix)]
fn parse_df(table: &str) -> Option<u64> {
    let words: Vec<&str> = table.lines().last()?.split_whitespace().collect();
    let capacity = words.iter().position(|w| w.strip_suffix('%').is_some_and(|n| n.parse::<u32>().is_ok()))?;
    words.get(capacity.checked_sub(1)?)?.parse::<u64>().ok()?.checked_mul(1024)
}

#[cfg(windows)]
fn free_space(dir: &Path) -> Result<u64, String> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDiskFreeSpaceExW(dir: *const u16, free: *mut u64, total: *mut u64, all_free: *mut u64) -> i32;
    }
    let name: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
    let mut free = 0;
    // SAFETY: the name ends with NUL, `free` is valid for the call, and the other two may be null.
    let ok = unsafe { GetDiskFreeSpaceExW(name.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut()) };
    if ok == 0 { Err(std::io::Error::last_os_error().to_string()) } else { Ok(free) }
}

/// The directories that can be a downloaded IDE: `ides/<code>-<build>` holds
/// what the archive has, which is one directory except in a Windows ZIP.
pub fn places(user: &Path) -> Vec<PathBuf> {
    let list = |dir: &Path| fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect::<Vec<_>>();
    // Names with a dot are unfinished downloads.
    let hidden = |p: &PathBuf| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'));
    let ides = list(&user.join(HOME_DIR).join(DIR)).into_iter().filter(|p| !hidden(p));
    ides.flat_map(|d| std::iter::once(d.clone()).chain(list(&d))).collect()
}

/// The staging directory. Whoever holds the lock owns it.
struct Staging(PathBuf);

impl Staging {
    fn new(ides: &Path) -> Result<Self, String> {
        // An earlier download may have been killed. A disk image that macOS
        // does not let go stays, so every download has a name of its own.
        let old = fs::read_dir(ides).into_iter().flatten().flatten();
        for old in old.filter(|e| e.file_name().to_string_lossy().starts_with(".tmp.")) {
            Staging(old.path()).clear();
        }
        let staging = Staging(ides.join(format!(".tmp.{}-{:x}", std::process::id(), updater::random())));
        fs::create_dir(&staging.0).map_err(|e| format!("{}: {e}", staging.0.display()))?;
        Ok(staging)
    }

    fn mount(&self) -> PathBuf {
        self.0.join("mount")
    }

    fn unmount(&self) {
        if cfg!(target_os = "macos") && self.mount().exists() {
            let minute = Duration::from_secs(60);
            let _ = run_within(system("hdiutil").args(["detach", "-force"]).arg(self.mount()), minute);
        }
    }

    fn clear(&self) {
        self.unmount();
        let _ = fs::remove_dir_all(&self.0);
    }

    /// Unpacks with the system's tools, which keep permissions and signatures.
    fn unpack(&self, archive: &Path, to: &Path) -> Result<(), String> {
        fs::create_dir(to).map_err(|e| e.to_string())?;
        if !cfg!(target_os = "macos") {
            let flags = if cfg!(windows) { "-xf" } else { "-xzf" };
            return run(system("tar").arg(flags).arg(archive).arg("-C").arg(to)).map(drop);
        }
        let mount = self.mount();
        fs::create_dir(&mount).map_err(|e| e.to_string())?;
        let attach = ["attach", "-readonly", "-nobrowse", "-noautoopen", "-mountpoint"];
        run(system("hdiutil").args(attach).arg(&mount).arg(archive))?;
        let entries = fs::read_dir(&mount).map_err(|e| e.to_string())?.flatten();
        let app = entries.map(|e| e.path()).find(|p| p.extension().is_some_and(|e| e == "app"));
        let app = app.ok_or("the disk image has no application")?;
        run(system("ditto").arg(&app).arg(to.join(app.file_name().unwrap())))?;
        self.unmount();
        Ok(())
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        self.clear();
    }
}

pub fn download(user: &Path, name: Option<&OsString>, io: &mut Io) -> Result<i32, String> {
    let name = name.map_or(Ok("idea".into()), |n| text(n.clone()))?;
    let Some(product) = find_product(&name) else {
        let all: Vec<&str> = PRODUCTS.iter().map(|p| p.slug).collect();
        return Err(format!("unknown product {name}; one of {}", all.join(", ")));
    };
    match fetch(user, product, &Source::load(), io) {
        Ok(()) => Ok(0),
        Err(e) => {
            let _ = writeln!(io.err, "ide: {e}");
            Ok(1)
        }
    }
}

fn fetch(user: &Path, product: &Product, source: &Source, io: &mut Io) -> Result<(), String> {
    let ides = user.join(HOME_DIR).join(DIR);
    let named = |e: std::io::Error| format!("{}: {e}", ides.display());
    fs::create_dir_all(&ides).map_err(named)?;
    let lock = fs::File::options().create(true).truncate(false).write(true).open(ides.join(".lock")).map_err(named)?;
    if lock.try_lock().is_err() {
        return Err("another download of an IDE is still running; run this again later".into());
    }
    // Dropped before the lock.
    let staging = Staging::new(&ides)?;

    let small = staging.0.join("answer");
    source.get(&format!("{}?code={}&latest=true&type=release", source.feed, product.feed), &small, 1 << 24, &mut |_| true)?;
    let release = Release::parse(&fs::read(&small).map_err(|e| e.to_string())?, source, platform())?;
    let title = format!("{} {} (build {})", product.name, release.version, release.build);

    let same = |i: &Installed| i.code == product.code && i.build == release.build;
    if let Some(ide) = installed::all(user).into_iter().find(same) {
        io.out.line(format!("{title} is already installed: {}", ide.root().display()).as_bytes());
        next_steps(&ide, io);
        return Ok(());
    }
    let target = ides.join(format!("{}-{}", product.code, release.build));
    if target.exists() {
        return Err(format!("{} exists, but has no working IDE; delete it and try again", target.display()));
    }

    let _ = writeln!(io.err, "{title}, {} to download from {}", gb(release.size), release.link);
    let free = free_space(&ides)?;
    if free < release.space() {
        return Err(format!("this needs {} of free disk space, and {} has {}", gb(release.space()), ides.display(), gb(free)));
    }
    source.get(&release.checksum, &small, 4096, &mut |_| true)?;
    let expected = fs::read_to_string(&small).ok().as_deref().and_then(parse_checksum);
    let expected = expected.ok_or_else(|| format!("no SHA-256 in {}", release.checksum))?;

    let archive = staging.0.join(format!("archive{}", platform().1));
    let mut shown = 0;
    let cancel = io.out.cancel.clone();
    source.get(&release.link, &archive, release.size, &mut |bytes| {
        let tenth = bytes.saturating_mul(10) / release.size;
        if tenth > shown {
            shown = tenth;
            let _ = writeln!(io.err, "downloaded {}0%, {} of {}", tenth, gb(bytes), gb(release.size));
        }
        !cancel.cancelled()
    })?;
    let actual = sha256(&archive).map_err(|e| e.to_string())?;
    if actual != expected {
        return Err(format!("the download is damaged: its SHA-256 is {actual}, not {expected}"));
    }
    let _ = writeln!(io.err, "SHA-256 verified: {expected}; unpacking");

    let new = staging.0.join("new");
    staging.unpack(&archive, &new).map_err(|e| format!("cannot unpack the IDE: {e}"))?;
    let find = |dir: &Path| {
        let inside = fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path());
        std::iter::once(dir.to_path_buf()).chain(inside).find_map(|p| Installed::at(&p, user))
    };
    if cancel.cancelled() {
        return Err("cancelled".into());
    }
    if find(&new).is_none() {
        return Err("the archive has no JetBrains IDE".into());
    }
    fs::rename(&new, &target).map_err(|e| format!("{}: {e}", target.display()))?;
    let ide = find(&target).ok_or("the IDE is gone")?;
    io.out.line(format!("{title} is in {}", ide.root().display()).as_bytes());
    next_steps(&ide, io);
    Ok(())
}

fn next_steps(ide: &Installed, io: &mut Io) {
    io.out.line(format!("Start it, with a project if you like: redvig ide start \"{}\" [PROJECT]", ide.root().display()).as_bytes());
    first_run(ide, io);
}

/// What redvig leaves to the user, and how the plugin gets into the IDE. The
/// plugin comes after the first start: on macOS and Windows it is inside the
/// settings directory, and an IDE that finds one may not offer to import settings.
pub fn first_run(ide: &Installed, io: &mut Io) {
    let steps = format!(
        "\
On its first start the IDE asks questions that only the user answers, in its windows:
  - the JetBrains user agreement, and whether to share usage data
  - the license: sign in, a trial, or the free mode where the product has one
  - whether to trust the project
redvig changes no settings of the IDE and accepts nothing for the user. Agents: ask the user, and wait.
Then add the redvig plugin, and restart the IDE to load it:
  redvig ide install \"{}\"",
        ide.root().display()
    );
    io.out.line(steps.as_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn products_have_the_names_people_type() {
        for name in ["idea", "IDEA", "IntelliJ IDEA", "intellij-idea", "iu"] {
            assert_eq!(find_product(name).unwrap().feed, "IIU", "{name}");
        }
        assert_eq!(find_product("PyCharm").unwrap().code, "PY");
        assert!(find_product("eclipse").is_none() && find_product("").is_none());
    }

    #[cfg(not(feature = "update-fixture"))]
    #[test]
    fn only_jetbrains_hosts() {
        let source = Source::load();
        for url in ["https://download.jetbrains.com/a", "https://download-cdn.jetbrains.com/a?b=c", &source.feed] {
            assert!(source.check(url).is_ok(), "{url}");
        }
        for url in [
            "http://download.jetbrains.com/a",
            "https://jetbrains.com.evil.example/a",
            "https://evil.example/.jetbrains.com",
            "https://evil.example?.jetbrains.com",
            "https://evil.example#.jetbrains.com",
            "https://evil.example\\.jetbrains.com/a",
            "https://user@download.jetbrains.com/a",
            "https://download.jetbrains.com:8443/a",
            "https://eviljetbrains.com/a",
            "file:///etc/passwd",
            "",
        ] {
            assert!(source.check(url).is_err(), "{url}");
        }
    }

    #[cfg(not(feature = "update-fixture"))]
    #[test]
    fn the_feed() {
        let feed = |link: &str, checksum: &str, build: &str| {
            let file = serde_json::json!({ "link": link, "size": 2_000_000_000u64, "checksumLink": checksum });
            let release = serde_json::json!({ "version": "2026.3.2", "build": build, "downloads": { "linux": file } });
            serde_json::json!({ "IIU": [release] }).to_string().into_bytes()
        };
        let parse = |feed: &[u8], key| Release::parse(feed, &Source::load(), (key, ".tar.gz"));
        let (link, sum) = ("https://download.jetbrains.com/i.tar.gz", "https://download.jetbrains.com/i.tar.gz.sha256");

        let good = parse(&feed(link, sum, "263.9005.84"), "linux").unwrap();
        assert_eq!((good.version.as_str(), good.build.as_str(), good.link.as_str()), ("2026.3.2", "263.9005.84", link));
        assert_eq!(good.space(), 9_000_000_000);

        let error = |feed: &[u8], key| parse(feed, key).unwrap_err();
        assert!(error(&feed(link, sum, "263.9005.84"), "windowsZip").contains("offers no .tar.gz"));
        assert!(error(&feed("https://evil.example/i.tar.gz", sum, "263.1"), "linux").contains("refused"));
        assert!(error(&feed(link, "http://download.jetbrains.com/s", "263.1"), "linux").contains("refused"));
        assert!(error(&feed(link, sum, "../../bin"), "linux").contains("build number"));
        assert!(error(b"{\"IIU\":[]}", "linux").contains("no release"));
        assert!(error(b"<html>", "linux").contains("release feed"));
    }

    #[test]
    fn checksum_files() {
        let hash = "f0adb58fcf9bf115f8d5c066684db4e84058b084055e8d3e7058fd6cda2761ba";
        assert_eq!(parse_checksum(&format!("{hash} *idea-2026.3.2-aarch64.dmg\n")).unwrap(), hash);
        assert_eq!(parse_checksum(&hash.to_uppercase()).unwrap(), hash);
        assert!(parse_checksum("").is_none() && parse_checksum("<html>").is_none());
        assert!(parse_checksum(&hash[1..]).is_none());
    }

    #[cfg(unix)]
    #[test]
    fn a_stuck_tool_ends() {
        let error = run_within(system("sleep").arg("60"), Duration::from_millis(50)).unwrap_err();
        assert!(error.contains("sleep: no answer"), "{error}");
        assert!(run(&mut system("no-such-tool")).is_err());
        assert_eq!(run(system("echo").arg("a")).unwrap(), "a");
    }

    #[cfg(unix)]
    #[test]
    fn free_disk_space() {
        let head = "Filesystem 1024-blocks Used Available Capacity Mounted on\n";
        assert_eq!(parse_df(&format!("{head}/dev/disk3s1 100 60 40 60% /System/Volumes/My Data")), Some(40 * 1024));
        assert_eq!(parse_df(&format!("{head}map auto home 100 60 40 60% /home")), Some(40 * 1024));
        assert_eq!(parse_df(head), None);
        assert!(free_space(&std::env::temp_dir()).unwrap() > 0);
    }
}
