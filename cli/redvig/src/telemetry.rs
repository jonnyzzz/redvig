//! One event, `redvig_active`, at most once in 7 days for an installation
//! (specs/cli/telemetry.md). A new event or field needs a change of that spec
//! and of the privacy policy (website/layouts/privacy.html) first.

use std::collections::BTreeMap;
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::Duration;

use serde_json::{Value, json};

use crate::{contain, tools, updater};

/// The public, write-only key of the PostHog project.
const KEY: &str = "phc_IPtbjwwy9YIGg0YNHNxYBePijvTvHEcKAjohah6obYW";
/// Days from one event to the next.
const WEEK: u64 = 7;
/// Calls are written to the state together, this long after the first one.
const PAUSE: Duration = Duration::from_secs(10);
/// 2026-01-01 as a number of days. A clock before it is wrong.
const FIRST_DAY: u64 = 20_454;

/// Printed at the start of `redvig mcp`, by the first command that is counted, and when redvig is installed.
pub const NOTICE: &str = "\
redvig sends usage statistics at most once a week: a random ID, the version, the platform, and how often each command ran.
Never your code, paths, or searches. To turn this off, set REDVIG_ANALYTICS=0 or DO_NOT_TRACK=1. https://redvig.dev/privacy/";

/// How a command was called.
const MCP: &str = "mcp";
const CLI: &str = "cli";

/// The calls of each command, by the way it was called, and how many of them failed.
type Calls = BTreeMap<(&'static str, &'static str), [u64; 2]>;

/// The calls of this process that are not in the state yet.
static CALLS: Mutex<Calls> = Mutex::new(Calls::new());
static CALLED: Condvar = Condvar::new();

fn add(to: &mut Calls, from: &Calls) {
    for (name, [calls, failed]) in from {
        let sum = to.entry(*name).or_default();
        *sum = [sum[0].saturating_add(*calls), sum[1].saturating_add(*failed)];
    }
}

/// Counts one MCP call of a command, in memory. `name` is one of [`tools::TOOLS`].
pub fn count(name: &'static str, failed: bool) {
    let mut calls = CALLS.lock().unwrap_or_else(PoisonError::into_inner);
    add(&mut calls, &Calls::from([((MCP, name), [1, failed as u64])]));
    CALLED.notify_one();
}

fn take_calls() -> Calls {
    std::mem::take(&mut *CALLS.lock().unwrap_or_else(PoisonError::into_inner))
}

/// Where the event goes. Only the fixture build can change any of it.
struct Config {
    url: String,
    ca: Option<PathBuf>,
    /// Instead of the clock.
    today: Option<u64>,
    /// Files that only a container has.
    container: Vec<PathBuf>,
}

impl Config {
    /// `None` when this build never sends anything.
    #[cfg(not(feature = "update-fixture"))]
    fn load() -> Option<Config> {
        crate::version::is_release_build().then(|| Config {
            url: "https://us.i.posthog.com/i/v0/e/".into(),
            ca: None,
            today: None,
            container: vec!["/.dockerenv".into(), "/run/.containerenv".into()],
        })
    }

    /// The test-only build sends to a local server, or nowhere.
    #[cfg(feature = "update-fixture")]
    fn load() -> Option<Config> {
        let var = |name: &str| std::env::var(format!("REDVIG_TEST_TELEMETRY_{name}")).ok();
        Some(Config {
            url: var("URL")?,
            ca: var("CA").map(PathBuf::from),
            today: var("DAY").and_then(|d| d.parse().ok()),
            container: var("CONTAINER").map(PathBuf::from).into_iter().collect(),
        })
    }

    /// The UTC day, counted from 1970.
    fn today(&self) -> Option<u64> {
        let clock = || Some(std::time::UNIX_EPOCH.elapsed().ok()?.as_secs() / (24 * 3600));
        self.today.or_else(clock).filter(|day| *day >= FIRST_DAY)
    }
}

/// The usage statistics of one `redvig mcp`.
pub struct Usage {
    home: PathBuf,
    config: Config,
}

impl Usage {
    /// `None` when they are off, or when this build never sends them. `home` is `~/.redvig`.
    pub fn load(home: PathBuf) -> Option<Usage> {
        let usage = Usage { home, config: Config::load()? };
        (!usage.is_off()).then_some(usage)
    }

    fn is_off(&self) -> bool {
        is_off(&self.home, &self.config.container, |name| std::env::var_os(name))
    }

    /// Records this session and its calls in the background, and sends the
    /// event when it is due. Never waits, prints, or fails.
    pub fn start(self: std::sync::Arc<Self>) {
        let _ = std::thread::Builder::new().spawn(move || {
            loop {
                self.record(&take_calls(), true);
                let calls = CALLS.lock().unwrap_or_else(PoisonError::into_inner);
                drop(CALLED.wait_while(calls, |calls| calls.is_empty()));
                std::thread::sleep(PAUSE);
            }
        });
    }

    /// Records one command of the command line, and prints the notice before the first one that is ever counted. It
    /// takes well under a millisecond, and the command ends without waiting for a request.
    pub fn command(&self, name: &'static str, failed: bool, stderr: &mut dyn Write) {
        if !self.home.join("telemetry/state.json").exists() {
            let _ = writeln!(stderr, "{NOTICE}");
        }
        if let Some((_, _, claim)) = self.claim(&Calls::from([((CLI, name), [1, failed as u64])]), true) {
            // Nobody waits for the answer, so this counts as sent, whatever happens.
            let _ = post(&self.config, &body(&claim));
        }
    }

    /// Stores the last calls at the end of `redvig mcp`. A later session sends them.
    pub fn finish(&self) {
        let calls = take_calls();
        if !calls.is_empty() {
            self.record(&calls, false);
        }
    }

    /// `None` only says that it stopped early.
    fn record(&self, calls: &Calls, send: bool) -> Option<()> {
        // The file can be new.
        if self.is_off() {
            return None;
        }
        let (store, today, claim) = self.claim(calls, send)?;
        if !arrived(post(&self.config, &body(&claim))) {
            store.give_back(claim, today);
        }
        Some(())
    }

    /// The claim is on the disk before the request. Whatever ends this process
    /// or the request from here on, no other one sends the event again.
    fn claim(&self, calls: &Calls, send: bool) -> Option<(Store, u64, State)> {
        let today = self.config.today()?;
        let store = Store(self.home.join("telemetry"));
        let claim = store.claim(today, new_id()?, calls, send)?;
        Some((store, today, claim))
    }
}

/// The user's switches, and places that are not somebody's own computer.
fn is_off(home: &Path, container: &[PathBuf], var: impl Fn(&str) -> Option<std::ffi::OsString>) -> bool {
    const CI: &[&str] = &[
        "CI", "GITHUB_ACTIONS", "GITLAB_CI", "BUILDKITE", "TEAMCITY_VERSION", "JENKINS_URL", "TF_BUILD",
        "CODEBUILD_BUILD_ID", "KUBERNETES_SERVICE_HOST",
    ];
    let value = |name: &str| var(name).map(|v| v.to_string_lossy().into_owned()).unwrap_or_default();
    let set = |name: &str| !["", "0", "false"].iter().any(|no| value(name).trim().eq_ignore_ascii_case(no));
    set("DO_NOT_TRACK")
        || ["0", "false", "off", "no"].iter().any(|no| value("REDVIG_ANALYTICS").trim().eq_ignore_ascii_case(no))
        // Also when it cannot be checked.
        || home.join("no-telemetry").try_exists().unwrap_or(true)
        || CI.iter().any(|name| set(name))
        || container.iter().any(|file| file.exists())
}

/// What `telemetry/state.json` holds. Days are UTC days, counted from 1970.
#[derive(Clone, Debug, PartialEq)]
struct State {
    id: String,
    /// The last day with a session.
    seen: u64,
    /// The days with a session since the last event, at most a week.
    days: u64,
    /// The day of the last event.
    sent: Option<u64>,
    /// The day of the last try that did not reach the server.
    tried: Option<u64>,
    /// Since the last event.
    calls: Calls,
}

impl State {
    /// Records a session. Whether the event is due.
    ///
    /// A clock that went back changes nothing until it passes `seen` again: a
    /// clock that jumps to and fro would otherwise make an event each time.
    fn record(&mut self, today: u64) -> bool {
        if today < self.seen {
            return false;
        }
        if today > self.seen {
            self.seen = today;
            self.days = (self.days + 1).min(WEEK);
        }
        let due = match self.sent {
            Some(sent) => today >= sent + WEEK,
            // Not on the first day: a machine that is thrown away sends nothing.
            None => self.days >= 2,
        };
        due && self.tried != Some(today)
    }

    fn parse(text: &str) -> Option<State> {
        let json: Value = serde_json::from_str(text).ok()?;
        let day = |name: &str| match &json[name] {
            Value::Null => Some(None),
            day => day.as_u64().map(Some),
        };
        let state = State {
            id: json["id"].as_str()?.into(),
            seen: day("seen")??,
            days: day("days")??,
            sent: day("sent")?,
            tried: day("tried")?,
            // Only names that redvig knows, whatever the file says.
            calls: json["calls"]
                .as_object()?
                .iter()
                .filter_map(|(name, n)| Some((known(name)?, [n[0].as_u64()?, n[1].as_u64()?])))
                .collect(),
        };
        let id = state.id.len() == 36 && state.id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-');
        (id && state.days <= WEEK && state.sent.max(state.tried) <= Some(state.seen)).then_some(state)
    }

    fn json(&self) -> String {
        let State { id, seen, days, sent, tried, calls } = self;
        let calls: BTreeMap<String, &[u64; 2]> = calls.iter().map(|((way, name), n)| (format!("{way}_{name}"), n)).collect();
        json!({ "id": id, "seen": seen, "days": days, "sent": sent, "tried": tried, "calls": calls }).to_string()
    }
}

/// `mcp_rg` in its parts, when redvig has that command.
fn known(name: &str) -> Option<(&'static str, &'static str)> {
    let (way, name) = name.split_once('_')?;
    Some(([MCP, CLI].into_iter().find(|w| *w == way)?, tools::tool(name)?.name))
}

/// `~/.redvig/telemetry`: the state, and a lock for the time of a change.
struct Store(PathBuf);

impl Store {
    /// Records a session and calls. The state from before the claim, when the
    /// event is due and this process has to send it: never without `send`.
    fn claim(&self, today: u64, new_id: String, calls: &Calls, send: bool) -> Option<State> {
        let mut dir = fs::DirBuilder::new();
        // Without ~/.redvig there is nothing to record.
        dir.recursive(false);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut dir, 0o700);
        dir.create(&self.0).or_else(|e| if e.kind() == ErrorKind::AlreadyExists { Ok(()) } else { Err(e) }).ok()?;
        let lock = self.lock()?;
        lock.lock().ok()?;

        let new = State { id: new_id, seen: today, days: 1, sent: None, tried: None, calls: Calls::new() };
        let (old, mut state) = match fs::read(self.file()) {
            Ok(text) => match std::str::from_utf8(&text).ok().and_then(State::parse) {
                Some(state) => (Some(state.clone()), state),
                // Nobody knows when the last event was: maybe today.
                None => (None, State { days: 0, sent: Some(today), ..new }),
            },
            Err(e) if e.kind() == ErrorKind::NotFound => (None, new),
            Err(_) => return None,
        };
        add(&mut state.calls, calls);
        let due = state.record(today) && send;
        let claim = state.clone();
        if due {
            state = State { days: 0, sent: Some(today), tried: None, calls: Calls::new(), ..state };
        }
        if old.as_ref() != Some(&state) {
            self.write(&state, due)?;
        }
        due.then_some(claim)
    }

    /// The event did not reach the server: the next try is on another day.
    fn give_back(&self, claim: State, today: u64) -> Option<()> {
        let lock = self.lock()?;
        lock.lock().ok()?;
        let now = State::parse(&fs::read_to_string(self.file()).ok()?)?;
        if now.id != claim.id || now.sent != Some(today) {
            return None;
        }
        let days = (claim.days + now.days).min(WEEK);
        let mut calls = claim.calls;
        add(&mut calls, &now.calls);
        self.write(&State { days, sent: claim.sent, tried: Some(today), calls, ..now }, true)
    }

    fn file(&self) -> PathBuf {
        self.0.join("state.json")
    }

    fn lock(&self) -> Option<fs::File> {
        fs::File::options().create(true).truncate(false).write(true).open(self.0.join("lock")).ok()
    }

    /// Replaces the state. After `Some`, a `safe` one survives a crash and a power loss. Of any other, a power loss
    /// leaves the state before it, or a damaged one, which sends nothing for a week.
    fn write(&self, state: &State, safe: bool) -> Option<()> {
        let new = self.0.join("state.json.new");
        let written = fs::File::create(&new)
            .and_then(|mut file| file.write_all(state.json().as_bytes()).and_then(|()| if safe { file.sync_all() } else { Ok(()) }))
            .and_then(|()| fs::rename(&new, self.file()));
        #[cfg(unix)]
        let written = written.and_then(|()| if safe { fs::File::open(&self.0)?.sync_all() } else { Ok(()) });
        written.ok()
    }
}

/// The whole event. PostHog adds the time at which it arrives.
fn body(state: &State) -> Value {
    let mut event = json!({
        "api_key": KEY,
        "event": "redvig_active",
        "distinct_id": state.id,
        "properties": {
            "version": crate::version::version(),
            "platform": platform(),
            "days": state.days,
            "$process_person_profile": false,
            "$geoip_disable": true,
        },
    });
    for ((way, name), [calls, failed]) in &state.calls {
        event["properties"][format!("{way}_{name}")] = json!(calls);
        event["properties"][format!("{way}_{name}_failed")] = json!(failed);
    }
    event
}

/// As in the names of the release archives, such as `macos-arm64`.
fn platform() -> String {
    let cpu = match std::env::consts::ARCH {
        "aarch64" => "arm64",
        "x86_64" => "x64",
        other => other,
    };
    format!("{}-{cpu}", std::env::consts::OS)
}

/// One request with the system's `curl`, as the updater does. It goes on when this process ends.
fn post(config: &Config, body: &Value) -> Option<Child> {
    #[cfg(windows)]
    let curl = updater::system_dir().join("curl.exe");
    #[cfg(not(windows))]
    let curl = Path::new(if Path::new("/usr/bin/curl").exists() { "/usr/bin/curl" } else { "/bin/curl" });
    let mut command = Command::new(curl);
    // -q comes first: it ignores the user's .curlrc. No -L: the event goes to no other place.
    command.args(["-q", "-fs", "--proto", "=https", "--max-time", "5", "-A", "redvig"]);
    command.args(["-H", "Content-Type: application/json", "--data-binary", "@-"]);
    if let Some(ca) = &config.ca {
        command.arg("--cacert").arg(ca);
    }
    command.arg(&config.url).env_clear().envs(updater::clean_env());
    command.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null());
    contain::detach(&mut command);
    let mut child = command.spawn().ok()?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(body.to_string().as_bytes());
    }
    Some(child)
}

/// Waits for the request. `false` only when the event cannot have reached the
/// server; every other failure counts as sent.
fn arrived(request: Option<Child>) -> bool {
    let Some(mut child) = request else { return false };
    // No proxy or host by that name, no connection, no TLS, a bad certificate.
    !matches!(child.wait().ok().and_then(|status| status.code()), Some(5 | 6 | 7 | 35 | 60))
}

/// A random UUID, version 4.
fn new_id() -> Option<String> {
    let mut b = [0u8; 16];
    random(&mut b)?;
    b[6] = b[6] & 0x0f | 0x40;
    b[8] = b[8] & 0x3f | 0x80;
    let hex: String = b.iter().map(|b| format!("{b:02x}")).collect();
    Some([&hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..]].join("-"))
}

#[cfg(unix)]
fn random(to: &mut [u8]) -> Option<()> {
    std::io::Read::read_exact(&mut fs::File::open("/dev/urandom").ok()?, to).ok()
}

#[cfg(windows)]
fn random(to: &mut [u8]) -> Option<()> {
    #[link(name = "bcryptprimitives", kind = "raw-dylib")]
    unsafe extern "system" {
        fn ProcessPrng(data: *mut u8, len: usize) -> i32;
    }
    // SAFETY: the pointer and the length are of the same slice.
    (unsafe { ProcessPrng(to.as_mut_ptr(), to.len()) } != 0).then_some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "7f3c1b52-9d0e-4c7a-8a46-2f1d5b0c9e83";
    const DAY: u64 = 20_800;

    struct Dir(PathBuf);

    impl Dir {
        fn new() -> (Dir, Store) {
            let dir = std::env::temp_dir().join(format!("redvig-telemetry-{}", new_id().unwrap()));
            fs::create_dir(&dir).unwrap();
            let store = Store(dir.join("telemetry"));
            (Dir(dir), store)
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// The days with an event, and its count, when there are sessions on `days`.
    fn events(store: &Store, days: impl IntoIterator<Item = u64>) -> Vec<(u64, u64)> {
        days.into_iter().filter_map(|day| Some((day, store.claim(day, ID.into(), &Calls::new(), true)?.days))).collect()
    }

    #[cfg(not(feature = "update-fixture"))]
    #[test]
    fn a_development_build_sends_nothing() {
        assert!(Config::load().is_none());
    }

    #[test]
    fn the_whole_event() {
        let state = State { id: ID.into(), seen: DAY, days: 5, sent: Some(DAY - 7), tried: None, calls: Calls::from([((MCP, "rg"), [120, 3]), ((CLI, "rg"), [14, 0])]) };
        // A change here needs a change of specs/cli/telemetry.md and of the privacy policy first.
        let expected = json!({
            "api_key": "phc_IPtbjwwy9YIGg0YNHNxYBePijvTvHEcKAjohah6obYW",
            "event": "redvig_active",
            "distinct_id": ID,
            "properties": {
                "version": crate::version::version(),
                "platform": platform(),
                "days": 5,
                "cli_rg": 14,
                "cli_rg_failed": 0,
                "mcp_rg": 120,
                "mcp_rg_failed": 3,
                "$process_person_profile": false,
                "$geoip_disable": true,
            },
        });
        assert_eq!(body(&state), expected);
        let known = ["macos-arm64", "macos-x64", "linux-arm64", "linux-x64", "windows-arm64", "windows-x64"];
        assert!(known.contains(&platform().as_str()), "{}", platform());
    }

    #[test]
    fn from_the_second_day_once_a_week() {
        let (_dir, store) = Dir::new();
        assert_eq!(events(&store, [DAY, DAY, DAY]), []);
        assert_eq!(events(&store, [DAY + 3, DAY + 3]), [(DAY + 3, 2)]);
        // Every day, several sessions a day.
        let daily = (DAY + 3..DAY + 32).flat_map(|d| [d, d]);
        assert_eq!(events(&store, daily), [(DAY + 10, 7), (DAY + 17, 7), (DAY + 24, 7), (DAY + 31, 7)]);
        // Now and then.
        assert_eq!(events(&store, [DAY + 35, DAY + 90, DAY + 91, DAY + 97]), [(DAY + 90, 2), (DAY + 97, 2)]);
    }

    #[test]
    fn a_wrong_clock_never_makes_more_events() {
        let (_dir, store) = Dir::new();
        assert_eq!(events(&store, [DAY, DAY + 1]).len(), 1);
        // Back: nothing until the clock passes the last day again.
        assert_eq!(events(&store, DAY - 100..DAY + 8), []);
        assert_eq!(events(&store, [DAY + 8]), [(DAY + 8, 7)]);
        // To and fro, over more than a week each time.
        let jumps = (0..50).flat_map(|_| [DAY + 40, DAY]);
        assert_eq!(events(&store, jumps), [(DAY + 40, 1)]);

        let config = |today| Config { url: String::new(), ca: None, today: Some(today), container: vec![] };
        assert_eq!(config(0).today(), None);
        assert_eq!(config(DAY).today(), Some(DAY));
        assert!(Config { today: None, ..config(0) }.today().is_some_and(|d| d > FIRST_DAY));
    }

    #[test]
    fn after_a_failure_not_before_the_next_day() {
        let (_dir, store) = Dir::new();
        assert_eq!(events(&store, [DAY]), []);
        let claim = store.claim(DAY + 1, ID.into(), &Calls::from([((MCP, "rg"), [2, 1])]), true).unwrap();
        // While the request runs, others see it as sent.
        assert_eq!(events(&store, [DAY + 1]), []);
        store.give_back(claim, DAY + 1).unwrap();
        assert_eq!(events(&store, [DAY + 1, DAY + 1]), []);
        let claim = store.claim(DAY + 2, ID.into(), &Calls::from([((MCP, "ide"), [1, 0])]), true).unwrap();
        assert_eq!((claim.days, &claim.calls), (3, &Calls::from([((MCP, "ide"), [1, 0]), ((MCP, "rg"), [2, 1])])));
        // Midnight passed before the request failed.
        assert_eq!(events(&store, [DAY + 3]), []);
        store.give_back(claim, DAY + 2).unwrap();
        assert_eq!(events(&store, [DAY + 3, DAY + 9, DAY + 10]), [(DAY + 3, 4), (DAY + 10, 2)]);
    }

    #[test]
    fn calls_add_up_until_the_event() {
        let (_dir, store) = Dir::new();
        let rg = |n| Calls::from([((MCP, "rg"), [n, 1])]);
        assert_eq!(store.claim(DAY, ID.into(), &rg(3), true), None);
        // The end of a session stores its calls, also when the event is due, and sends nothing.
        assert_eq!(store.claim(DAY + 1, ID.into(), &rg(4), false), None);
        let claim = store.claim(DAY + 1, ID.into(), &Calls::from([((MCP, "refs"), [1, 0])]), true).unwrap();
        assert_eq!((claim.days, claim.calls), (2, Calls::from([((MCP, "refs"), [1, 0]), ((MCP, "rg"), [7, 2])])));
        // The next event starts from zero.
        assert_eq!(store.claim(DAY + 2, ID.into(), &rg(1), true), None);
        assert_eq!(store.claim(DAY + 8, ID.into(), &Calls::new(), true).unwrap().calls, rg(1));
        // A name that is no command of redvig never gets into an event.
        let text = fs::read_to_string(store.file()).unwrap().replace(r#""calls":{}"#, r#""calls":{"/home/me":[1,0],"wc":[1,0],"mcp_x":[1,0],"me_wc":[1,0],"mcp_wc":[2,0],"cli_wc":[3,1]}"#);
        assert_eq!(State::parse(&text).unwrap().calls, Calls::from([((MCP, "wc"), [2, 0]), ((CLI, "wc"), [3, 1])]));
    }

    #[test]
    fn a_damaged_state_waits_a_week() {
        let good = State { id: ID.into(), seen: DAY, days: 3, sent: Some(DAY - 3), tried: None, calls: Calls::from([((MCP, "rg"), [5, 1])]) };
        assert_eq!(State::parse(&good.json()), Some(good.clone()));
        let sent_later = State { sent: Some(DAY + 1), ..good.clone() }.json();
        let other_id = State { id: "me@example.com".into(), ..good }.json();
        for text in ["", "{", "[]", r#"{"id":1}"#, &sent_later, &other_id, "\0\0\0"] {
            let (_dir, store) = Dir::new();
            fs::create_dir(&store.0).unwrap();
            fs::write(store.file(), text).unwrap();
            assert_eq!(events(&store, DAY..DAY + 10), [(DAY + 7, 7)], "{text}");
        }
    }

    #[test]
    fn without_a_stored_claim_nothing_is_sent() {
        // No ~/.redvig.
        let (dir, store) = Dir::new();
        assert_eq!(events(&Store(dir.0.join("none/telemetry")), DAY..DAY + 10), []);
        assert!(!dir.0.join("none").exists());
        // The new state cannot be written, as on a full disk.
        assert_eq!(events(&store, [DAY]), []);
        let before = fs::read(store.file()).unwrap();
        fs::create_dir(store.0.join("state.json.new")).unwrap();
        assert_eq!(events(&store, DAY + 1..DAY + 10), []);
        assert_eq!(fs::read(store.file()).unwrap(), before);
    }

    #[test]
    fn parallel_sessions_make_one_claim() {
        let (_dir, store) = Dir::new();
        for (day, expected) in [(DAY, 0), (DAY + 1, 1), (DAY + 2, 0), (DAY + 8, 1)] {
            let claims = std::sync::atomic::AtomicUsize::new(0);
            std::thread::scope(|scope| {
                for _ in 0..16 {
                    scope.spawn(|| {
                        let claim = store.claim(day, new_id().unwrap(), &Calls::from([((MCP, "rg"), [1, 0])]), true);
                        claims.fetch_add(claim.is_some() as usize, std::sync::atomic::Ordering::Relaxed);
                    });
                }
            });
            assert_eq!(claims.into_inner(), expected, "day {day}");
        }
    }

    #[test]
    fn off_switches() {
        let (dir, _) = Dir::new();
        let off = |name: &str, value: &str| is_off(&dir.0, &[], |n| (n == name).then(|| value.into()));
        assert!(!off("", ""));
        for (name, value) in [
            ("DO_NOT_TRACK", "1"), ("DO_NOT_TRACK", "yes"), ("REDVIG_ANALYTICS", "0"), ("REDVIG_ANALYTICS", "Off"),
            ("REDVIG_ANALYTICS", "false"), ("REDVIG_ANALYTICS", "no"), ("CI", "true"), ("GITHUB_ACTIONS", "true"),
            ("KUBERNETES_SERVICE_HOST", "10.0.0.1"),
        ] {
            assert!(off(name, value), "{name}={value}");
        }
        for (name, value) in [
            ("DO_NOT_TRACK", ""), ("DO_NOT_TRACK", "0"), ("DO_NOT_TRACK", "false"), ("REDVIG_ANALYTICS", "1"), ("REDVIG_ANALYTICS", ""),
            ("REDVIG_NO_UPDATE", "1"), ("CI", "false"), ("CI", ""),
        ] {
            assert!(!off(name, value), "{name}={value}");
        }
        fs::write(dir.0.join("file"), "").unwrap();
        assert!(is_off(&dir.0, &[dir.0.join("file")], |_| None), "a container");
        fs::write(dir.0.join("no-update"), "").unwrap();
        assert!(!is_off(&dir.0, &[], |_| None));
        fs::write(dir.0.join("no-telemetry"), "").unwrap();
        assert!(is_off(&dir.0, &[], |_| None));
    }

    #[test]
    fn ids_are_random_uuids() {
        let (a, b) = (new_id().unwrap(), new_id().unwrap());
        assert_ne!(a, b);
        for id in [a, b] {
            let dashes: Vec<_> = id.match_indices('-').map(|(i, _)| i).collect();
            assert_eq!((id.len(), dashes), (36, vec![8, 13, 18, 23]), "{id}");
            assert!(id.as_bytes()[14] == b'4' && b"89ab".contains(&id.as_bytes()[19]), "{id}");
        }
    }
}
