//! Auto-update for `redvig mcp` (specs/distribution/updates.md): download the
//! current install script, verify it, and run it when its ID is new.

use std::collections::hash_map::RandomState;
use std::ffi::OsString;
use std::fs;
use std::hash::{BuildHasher, Hasher};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime};

use crate::contain::{self, Containment};
use crate::launcher;
use crate::script::{self, SCRIPT_NAME};
use crate::sshsig::PublicKey;

const LOG_RETENTION: Duration = Duration::from_secs(30 * 24 * 3600);
const DOWNLOAD_RETENTION: Duration = Duration::from_secs(24 * 3600);
const POLL: Duration = Duration::from_millis(50);

/// What the updater trusts and how often it runs. Only the fixture build can
/// change any of it.
pub struct Config {
    pub base_url: String,
    pub keys: Vec<PublicKey>,
    pub ca: Option<PathBuf>,
    pub first: (Duration, Duration),
    pub every: (Duration, Duration),
    pub deadline: Duration,
}

impl Config {
    /// `None` when this build never updates itself.
    #[cfg(not(feature = "update-fixture"))]
    pub fn load() -> Option<Config> {
        if !crate::version::is_release_build() {
            return None;
        }
        Some(Config {
            base_url: "https://redvig.dev".into(),
            keys: script::built_in_keys().ok()?,
            ca: None,
            first: (Duration::from_secs(1), Duration::from_secs(60)),
            every: (Duration::from_secs(3 * 3600), Duration::from_secs(8 * 3600)),
            deadline: Duration::from_secs(3600),
        })
    }

    /// The test-only build takes its trust and timings from the environment.
    #[cfg(feature = "update-fixture")]
    pub fn load() -> Option<Config> {
        let var = |name: &str| std::env::var(format!("REDVIG_TEST_UPDATE_{name}")).ok();
        let ms = |name: &str| Some(Duration::from_millis(var(name)?.parse().ok()?));
        Some(Config {
            base_url: var("URL")?,
            keys: crate::sshsig::parse_allowed_signers(&fs::read_to_string(var("KEYS")?).ok()?).ok()?,
            ca: var("CA").map(PathBuf::from),
            first: (Duration::ZERO, Duration::from_millis(10)),
            every: (ms("INTERVAL_MS")?, ms("INTERVAL_MS")?),
            deadline: ms("DEADLINE_MS")?,
        })
    }
}

/// `~/.redvig`, and the paths the updater uses in it.
pub struct Home(pub PathBuf);

impl Home {
    fn bin(&self) -> PathBuf {
        self.0.join("bin")
    }
    fn update(&self) -> PathBuf {
        self.0.join("update")
    }
    fn logs(&self) -> PathBuf {
        self.0.join("logs")
    }

    /// The user's off switches. Read before every request and every install.
    fn updates_off(&self) -> bool {
        let env = std::env::var("REDVIG_NO_UPDATE").unwrap_or_default();
        self.0.join("no-update").exists() || is_yes(&env)
    }

    /// The active launcher: its installer ID, core path, and version.
    fn active(&self) -> Option<Active> {
        let text = fs::read_to_string(self.bin().join(if cfg!(windows) { "redvig.cmd" } else { "redvig" })).ok()?;
        Some(Active {
            id: launcher::launcher_installer_id(&text)?,
            core: launcher::launcher_core_path(&text, &self.bin()),
            version: launcher::launcher_version(&text).unwrap_or_default(),
        })
    }
}

pub fn is_yes(value: &str) -> bool {
    ["1", "true", "yes", "on"].iter().any(|v| value.eq_ignore_ascii_case(v))
}

struct Active {
    id: String,
    core: Option<PathBuf>,
    version: String,
}

/// The update loop of one `redvig mcp` process.
pub struct Session {
    home: Home,
    config: Config,
    /// The ID this process was started from; `None` when another install
    /// replaced the launcher before the process looked.
    id: Option<String>,
    notified: bool,
}

impl Session {
    /// `None` when there is no baseline to update from.
    pub fn start(home: PathBuf, config: Config) -> Option<Session> {
        let home = Home(home);
        let active = home.active()?;
        let running = std::env::current_exe().and_then(fs::canonicalize).ok()?;
        let same = active.core.and_then(|c| fs::canonicalize(c).ok()).is_some_and(|c| same_path(&c, &running));
        Some(Session { home, config, id: same.then_some(active.id), notified: false })
    }

    /// Checks forever. `notify` gets the restart notice, `log` one line for a
    /// failed check.
    pub fn run(mut self, notify: &dyn Fn(&str), log: &dyn Fn(&str)) {
        std::thread::sleep(jitter(self.config.first));
        loop {
            if let Err(e) = self.check(notify) {
                log(&format!("redvig: update check failed: {e}"));
            }
            std::thread::sleep(jitter(self.config.every));
        }
    }

    fn check(&mut self, notify: &dyn Fn(&str)) -> Result<(), String> {
        // A restart notice comes before any download, so a failing network
        // cannot hide it.
        let Some(active) = self.home.active() else { return Ok(()) };
        self.notice(&active, notify);
        delete_old(&self.home.logs(), "update-", LOG_RETENTION);
        // A session that ends in the middle of a check leaves its downloads.
        delete_old(&self.home.update(), "check-", DOWNLOAD_RETENTION);

        let dir = self.home.update().join(format!("check-{}-{:x}", std::process::id(), random()));
        private_dir(&self.home.update()).and_then(|()| private_dir(&dir)).map_err(|e| format!("{}: {e}", dir.display()))?;
        let result = self.update(&dir, &active.id);
        let _ = fs::remove_dir_all(&dir);

        // The launcher is the commit point: whatever happened to the
        // installer, it says which version is installed now.
        if let Some(now) = self.home.active() {
            self.notice(&now, notify);
            if now.id != active.id {
                return Ok(());
            }
        }
        result
    }

    fn notice(&mut self, active: &Active, notify: &dyn Fn(&str)) {
        if !self.notified && self.id.as_ref() != Some(&active.id) {
            self.notified = true;
            notify(&format!("redvig {} is installed - restart your agent session to use it.", active.version));
        }
    }

    fn update(&self, dir: &Path, active_id: &str) -> Result<(), String> {
        let file = dir.join(SCRIPT_NAME);
        for name in [format!("{SCRIPT_NAME}.sig"), SCRIPT_NAME.to_string()] {
            if self.home.updates_off() {
                return Ok(());
            }
            let url = format!("{}/{name}?t={:x}", self.config.base_url, random());
            download(&url, &dir.join(&name), self.config.ca.as_deref())?;
        }
        let (id, _) = script::verify_file(&file, &self.config.keys)?;
        if id == active_id || self.home.updates_off() {
            return Ok(());
        }

        let mut supervisor = Command::new(std::env::current_exe().map_err(|e| e.to_string())?);
        supervisor.arg("update-run").arg(&file).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        contain::detach(&mut supervisor);
        let status = supervisor.status().map_err(|e| format!("cannot start the update: {e}"))?;
        match status.code() {
            Some(INSTALLED | SUPERSEDED | SKIPPED) => Ok(()),
            _ => Err(format!("the installer failed, see {}", self.home.logs().display())),
        }
    }
}

// Exit codes of `redvig update-run`.
const INSTALLED: i32 = 0;
const FAILED: i32 = 1;
const SKIPPED: i32 = 2;
const SUPERSEDED: i32 = 3;

/// `redvig update-run <file>`: the supervisor. It outlives `redvig mcp`, holds
/// the update lock, and ends the installer at the deadline.
pub fn supervise(home: PathBuf, config: &Config, file: &Path) -> i32 {
    let home = Home(home);
    if home.updates_off() {
        return SKIPPED;
    }
    let Ok(lock) = fs::File::options().create(true).truncate(false).write(true).open(home.update().join("update.lock"))
    else {
        return FAILED;
    };
    if lock.try_lock().is_err() {
        return SKIPPED;
    }
    let Some(before) = home.active() else { return SKIPPED };
    let mut log = match open_log(&home.logs()) {
        Ok(log) => log,
        Err(_) => return FAILED,
    };
    let result = install(&home, config, file, &before.id, &mut log);
    // The lock is held until here: nothing the installer started is left.
    drop(lock);
    match result {
        Ok(code) => code,
        Err(e) => {
            use std::io::Write;
            let _ = writeln!(log, "redvig: update failed: {e}");
            FAILED
        }
    }
}

fn install(home: &Home, config: &Config, file: &Path, before: &str, log: &mut fs::File) -> Result<i32, String> {
    // Verified again: this process runs these bytes and trusts no caller.
    let (id, _) = script::verify_file(file, &config.keys)?;
    if id == before {
        return Ok(SKIPPED);
    }
    let text = |e: std::io::Error| e.to_string();
    let containment = Containment::enter().map_err(text)?;
    let mut command = installer_command(file);
    command
        .current_dir(home.update())
        .env_clear()
        .envs(clean_env())
        .env("REDVIG_UPDATE", "1")
        .stdin(Stdio::null())
        .stdout(log.try_clone().map_err(text)?)
        .stderr(log.try_clone().map_err(text)?);
    if let Some(ca) = &config.ca {
        command.env("CURL_CA_BUNDLE", ca);
    }
    containment.prepare(&mut command);
    let mut child = command.spawn().map_err(text)?;
    let end = Instant::now() + config.deadline;
    loop {
        if child.try_wait().map_err(text)?.is_some() {
            break;
        }
        if Instant::now() >= end {
            containment.kill(&mut child);
            break;
        }
        std::thread::sleep(POLL);
    }
    match home.active() {
        Some(now) if now.id == id => Ok(INSTALLED),
        Some(now) if now.id != before => Ok(SUPERSEDED),
        _ => Err("the installer did not replace the launcher".into()),
    }
}

#[cfg(unix)]
fn installer_command(file: &Path) -> Command {
    let mut c = Command::new("/bin/sh");
    c.arg(file);
    c
}

#[cfg(windows)]
fn installer_command(file: &Path) -> Command {
    let mut c = Command::new(system_dir().join(r"WindowsPowerShell\v1.0\powershell.exe"));
    c.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"]).arg(file);
    c
}

#[cfg(windows)]
pub fn system_dir() -> PathBuf {
    let cmd = PathBuf::from(crate::commands::system_cmd_exe());
    cmd.parent().map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from(r"C:\Windows\System32"))
}

/// The environment of the installer and of the system's tools: an allowlist. An agent may
/// run in a checkout that controls `PATH`, `TAR_OPTIONS`, and the like.
pub fn clean_env() -> Vec<(OsString, OsString)> {
    const COPIED: &[&str] = &[
        "HOME", "USER", "LOGNAME", "LANG", "TZ", "TMPDIR", "http_proxy", "https_proxy", "no_proxy", "HTTP_PROXY",
        "HTTPS_PROXY", "NO_PROXY",
    ];
    #[cfg(windows)]
    const PLATFORM: &[&str] =
        &["USERPROFILE", "USERNAME", "LOCALAPPDATA", "APPDATA", "TEMP", "TMP", "PROCESSOR_ARCHITECTURE"];
    #[cfg(not(windows))]
    const PLATFORM: &[&str] = &[];

    let mut env: Vec<(OsString, OsString)> = std::env::vars_os()
        .filter(|(k, _)| {
            k.to_str().is_some_and(|k| {
                let same = |n: &&str| if cfg!(windows) { n.eq_ignore_ascii_case(k) } else { *n == k };
                COPIED.iter().any(|n| same(n)) || PLATFORM.iter().any(|n| same(n)) || k.starts_with("LC_")
            })
        })
        .collect();
    #[cfg(unix)]
    env.push(("PATH".into(), "/usr/bin:/bin:/usr/sbin:/sbin".into()));
    #[cfg(windows)]
    {
        let system = system_dir();
        let windows = system.parent().map(Path::to_path_buf).unwrap_or_else(|| system.clone());
        let shell = system.join(r"WindowsPowerShell\v1.0");
        let path = format!("{};{};{}", system.display(), windows.display(), shell.display());
        env.push(("PATH".into(), path.into()));
        env.push(("PSModulePath".into(), shell.join("Modules").into()));
        // Without PATHEXT, PowerShell opens an .exe as a document and does not wait for it.
        env.push(("PATHEXT".into(), ".COM;.EXE;.BAT;.CMD".into()));
        // Without SystemDrive, Windows makes a directory named `%SystemDrive%` in the working directory.
        if let Some(std::path::Component::Prefix(drive)) = windows.components().next() {
            env.push(("SystemDrive".into(), drive.as_os_str().into()));
        }
        env.push(("SystemRoot".into(), windows.clone().into()));
        env.push(("windir".into(), windows.into()));
    }
    env
}

/// Downloads with the system `curl` (or `wget`), as the install script does:
/// it knows the machine's proxies and certificates, and the signature, not the
/// transport, is what makes the bytes trusted.
fn download(url: &str, to: &Path, ca: Option<&Path>) -> Result<(), String> {
    #[cfg(windows)]
    let tools = [system_dir().join("curl.exe")];
    #[cfg(not(windows))]
    let tools = ["/usr/bin/curl", "/bin/curl", "/usr/bin/wget", "/bin/wget"].map(PathBuf::from);
    let tool = tools.iter().find(|t| t.exists()).ok_or("no curl or wget in the system directories")?;

    let mut command = Command::new(tool);
    if tool.file_stem().is_some_and(|s| s == "curl") {
        // -q comes first: it ignores the user's .curlrc.
        command.args(["-q", "-fsSL", "--proto", "=https", "--proto-redir", "=https", "--max-time", "30"]);
        command.args(["--max-filesize", &script::MAX_SCRIPT.to_string()]);
        if let Some(ca) = ca {
            command.arg("--cacert").arg(ca);
        }
        command.arg("-o").arg(to).arg(url);
    } else {
        command.args(["-q", "-T", "30", "-O"]).arg(to).arg(url);
    }
    let mut child = command
        .env_clear()
        .envs(clean_env())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("cannot run {}: {e}", tool.display()))?;
    // `wget -T` limits each read, not the whole download.
    let end = Instant::now() + Duration::from_secs(35);
    loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(s) if s.success() => return Ok(()),
            Some(s) => return Err(format!("cannot download {url} ({s})")),
            None if Instant::now() >= end => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("cannot download {url} (timeout)"));
            }
            None => std::thread::sleep(POLL),
        }
    }
}

fn private_dir(path: &Path) -> std::io::Result<()> {
    let mut b = fs::DirBuilder::new();
    b.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
    b.create(path)
}

fn open_log(dir: &Path) -> std::io::Result<fs::File> {
    fs::create_dir_all(dir)?;
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    fs::File::options().create(true).append(true).open(dir.join(format!("update-{now}-{}.log", std::process::id())))
}

fn delete_old(dir: &Path, prefix: &str, keep: Duration) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(meta) = entry.metadata() else { continue };
        let ours = entry.file_name().to_str().is_some_and(|n| n.starts_with(prefix));
        if ours && meta.modified().ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age > keep) {
            let path = entry.path();
            let _ = if meta.is_dir() { fs::remove_dir_all(path) } else { fs::remove_file(path) };
        }
    }
}

fn same_path(a: &Path, b: &Path) -> bool {
    if cfg!(windows) { a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy()) } else { a == b }
}

/// Random enough for jitter and temporary names; nothing secret uses it.
pub fn random() -> u64 {
    RandomState::new().build_hasher().finish()
}

fn jitter((from, to): (Duration, Duration)) -> Duration {
    from + Duration::from_millis(random() % ((to - from).as_millis() as u64 + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jitter_stays_in_its_range() {
        let range = (Duration::from_secs(1), Duration::from_secs(60));
        for _ in 0..1000 {
            let d = jitter(range);
            assert!(d >= range.0 && d <= range.1, "{d:?}");
        }
        assert_eq!(jitter((Duration::ZERO, Duration::ZERO)), Duration::ZERO);
    }

    #[test]
    fn off_switch_values() {
        for v in ["1", "true", "YES", "On"] {
            assert!(is_yes(v), "{v}");
        }
        for v in ["", "0", "false", "off", "2"] {
            assert!(!is_yes(v), "{v}");
        }
    }

    /// The installer runs the core in this way, and then reads the exit code.
    #[cfg(windows)]
    #[test]
    fn the_installer_waits_for_the_core() {
        let dir = std::env::temp_dir().join(format!("redvig-installer-env-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("t.ps1");
        let text = "Set-StrictMode -Version Latest\n$null | & \"$env:SystemRoot\\System32\\cmd.exe\" /d /c 'exit 7'\nexit $LASTEXITCODE\n";
        fs::write(&file, text).unwrap();
        let done = installer_command(&file).current_dir(&dir).env_clear().envs(clean_env()).output().unwrap();
        let left: Vec<_> = fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name()).collect();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(done.status.code(), Some(7), "{}", String::from_utf8_lossy(&done.stderr));
        assert_eq!(left, ["t.ps1"]);
    }

    #[cfg(not(feature = "update-fixture"))]
    #[test]
    fn a_development_build_never_updates() {
        assert!(Config::load().is_none());
    }

    #[test]
    fn the_installer_environment_is_an_allowlist() {
        let env = clean_env();
        let names: Vec<_> = env.iter().map(|(k, _)| k.to_string_lossy().to_string()).collect();
        assert_eq!(names.iter().filter(|n| *n == "PATH").count(), 1);
        assert!(!names.iter().any(|n| n.starts_with("CARGO") || n.starts_with("TEST_") || n == "TAR_OPTIONS"));
    }

    #[test]
    fn only_our_old_files_are_deleted() {
        let dir = std::env::temp_dir().join(format!("redvig-logs-{}-{:x}", std::process::id(), random()));
        fs::create_dir_all(&dir).unwrap();
        let old = SystemTime::now() - LOG_RETENTION - Duration::from_secs(60);
        fs::create_dir(dir.join("check-1")).unwrap();
        fs::write(dir.join("check-1").join("install.sh"), "x").unwrap();
        for (name, time) in [("update-1.log", old), ("update-2.log", SystemTime::now()), ("other.log", old)] {
            fs::File::create(dir.join(name)).unwrap().set_modified(time).unwrap();
        }
        delete_old(&dir, "update-", LOG_RETENTION);
        delete_old(&dir, "check-", Duration::ZERO);
        let mut left: Vec<_> = fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name()).collect();
        left.sort();
        assert_eq!(left, ["other.log", "update-2.log"]);
        fs::remove_dir_all(&dir).unwrap();
    }
}
