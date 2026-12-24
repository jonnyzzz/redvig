//! The JetBrains IDEs on this machine, and the plugin in them.

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::Value;

/// The oldest build the plugin supports: `since-build` in its plugin.xml.
const SINCE_BUILD: u32 = 261;
/// The jar inside the plugin directory, as in the plugin's archive.
const JAR: &str = "redvig/lib/redvig.jar";

pub struct Installed {
    pub name: String,
    pub version: String,
    /// The directory that holds `plugins/`; the plugin calls it `ide.home`.
    pub home: PathBuf,
    pub supported: bool,
    /// Where this IDE keeps the plugins of this user.
    plugins: PathBuf,
}

#[derive(PartialEq)]
pub enum Plugin {
    Missing,
    /// The one of this redvig.
    Current,
    Other,
}

impl Installed {
    /// Reads `product-info.json` of the IDE at `path`: an application bundle on
    /// macOS, an installation directory elsewhere, or its `Contents`.
    pub fn at(path: &Path, user: &Path) -> Option<Self> {
        let infos = ["Contents/Resources/product-info.json", "Resources/product-info.json", "product-info.json"];
        let info = infos.iter().map(|i| path.join(i)).find(|i| i.is_file())?;
        let text = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).map(str::to_string);
        let json: Value = serde_json::from_slice(&fs::read(&info).ok()?).ok()?;
        let data = text(&json, "dataDirectoryName")?;
        // It becomes a path, so it must be one plain name.
        if data.is_empty() || data.contains(['/', '\\']) || data.starts_with('.') {
            return None;
        }
        let vendor = text(&json, "productVendor").filter(|v| v == "Google").unwrap_or_else(|| "JetBrains".into());
        let build = text(&json, "buildNumber")?;
        let major: u32 = build.split('.').next()?.parse().ok()?;
        // Gateway and the remote client open no projects of their own.
        let ide = !data.contains("Gateway") && !data.contains("Client");
        let dir = info.parent()?;
        Some(Installed {
            name: text(&json, "name")?,
            version: text(&json, "version")?,
            home: if dir.ends_with("Resources") { dir.parent()?.into() } else { dir.into() },
            supported: ide && major >= SINCE_BUILD,
            plugins: plugins_dir(user, &vendor, &data),
        })
    }

    pub fn plugin(&self, ours: Option<&Path>) -> Plugin {
        let Ok(there) = fs::read(self.plugins.join(JAR)) else { return Plugin::Missing };
        match ours.and_then(|p| fs::read(p).ok()) {
            Some(jar) if jar == there => Plugin::Current,
            _ => Plugin::Other,
        }
    }

    /// Puts the plugin in place in one step, so an IDE that starts meanwhile
    /// finds the old jar or the new one. Returns the jar's path.
    pub fn install(&self, ours: &Path) -> io::Result<PathBuf> {
        let jar = self.plugins.join(JAR);
        fs::create_dir_all(jar.parent().unwrap())?;
        let new = jar.with_extension(format!("new.{}", std::process::id()));
        let done = fs::copy(ours, &new).and_then(|_| fs::rename(&new, &jar));
        if done.is_err() {
            let _ = fs::remove_file(&new);
        }
        done.map(|()| jar)
    }
}

/// The IDE's default: `idea.plugins.path` can change it, which we do not read.
fn plugins_dir(user: &Path, vendor: &str, data: &str) -> PathBuf {
    if cfg!(target_os = "macos") {
        user.join("Library/Application Support").join(vendor).join(data).join("plugins")
    } else if cfg!(windows) {
        let roaming = std::env::var_os("APPDATA").map_or_else(|| user.join("AppData/Roaming"), PathBuf::from);
        roaming.join(vendor).join(data).join("plugins")
    } else {
        let share = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|p| p.is_absolute());
        share.unwrap_or_else(|| user.join(".local/share")).join(vendor).join(data)
    }
}

/// The IDEs in the places where installers, the Toolbox App, and Snap put them.
pub fn all(user: &Path) -> Vec<Installed> {
    let mut parents: Vec<PathBuf> = vec![];
    if cfg!(target_os = "macos") {
        parents.extend(["/Applications".into(), user.join("Applications")]);
    } else if cfg!(windows) {
        let env = |name: &str| std::env::var_os(name).filter(|v: &OsString| !v.is_empty()).map(PathBuf::from);
        parents.extend(env("ProgramFiles").map(|p| p.join("JetBrains")));
        parents.extend(env("LOCALAPPDATA").map(|p| p.join("Programs")));
        parents.extend(env("LOCALAPPDATA").map(|p| p.join("JetBrains/Toolbox/apps")));
    } else {
        parents.extend(["/opt".into(), "/opt/JetBrains".into(), user.join(".local/share/JetBrains/Toolbox/apps")]);
    }
    let mut paths: Vec<PathBuf> =
        parents.iter().filter_map(|p| fs::read_dir(p).ok()).flatten().flatten().map(|e| e.path()).collect();
    if cfg!(target_os = "linux") {
        let snaps = fs::read_dir("/snap").into_iter().flatten().flatten();
        paths.extend(snaps.map(|e| e.path().join("current")));
    }
    let mut found: Vec<Installed> = paths.iter().filter_map(|p| Installed::at(p, user)).collect();
    found.sort_by(|a, b| (&a.name, &a.home).cmp(&(&b.name, &b.home)));
    found
}
