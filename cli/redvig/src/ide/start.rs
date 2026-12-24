//! `redvig ide start`: starts an installed IDE and leaves it alone.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use super::download::{find_product, first_run, output, plain};
use super::installed::{self, Installed};
use crate::contain;
use crate::tools::{Context, Io, real_path};

pub fn start(cx: &Context, user: &Path, args: &[OsString], io: &mut Io) -> Result<i32, String> {
    let (ide, project) = choose(cx, user, args)?;
    let title = format!("{} {}", ide.name, ide.version);
    if !ide.supported {
        return Err(format!("{title} is not supported: the plugin needs 2026.1 or later"));
    }
    if let Some(pid) = running(&ide, user) {
        io.out.line(format!("{title} already runs, pid {pid}").as_bytes());
        let Some(project) = project else { return Ok(0) };
        let how = format!("redvig ide open --pid {pid} \"{}\"", project.display());
        let _ = writeln!(io.err, "ide: open the project in that IDE: {how}\nThat needs the redvig plugin there, see `redvig ide`.");
        return Ok(1);
    }
    if let Err(e) = launch(&ide, project.as_deref()) {
        let _ = writeln!(io.err, "ide: cannot start {title}: {e}");
        return Ok(1);
    }
    io.out.line(format!("{title} is starting from {}", ide.root().display()).as_bytes());
    first_run(&ide, io);
    Ok(0)
}

/// The IDE and the project that the arguments name.
fn choose(cx: &Context, user: &Path, args: &[OsString]) -> Result<(Installed, Option<PathBuf>), String> {
    let mut rest = args;
    let mut ide = None;
    if let [first, tail @ ..] = args {
        let path = cx.cwd.join(first);
        let name = first.to_string_lossy();
        ide = if find_product(&name).is_some() || installed::all(user).iter().any(|i| plain(&i.name) == plain(&name)) {
            Some(newest(installed::all(user), Some(&name))?)
        } else {
            Installed::at(&path, user)
        };
        if ide.is_some() {
            rest = tail;
        } else if args.len() > 1 || !path.exists() {
            return Err(format!("{name} is not an IDE; see `redvig ide` and `redvig ide download`"));
        }
    }
    let project = match rest {
        [] => None,
        [p] => {
            let path = cx.cwd.join(p);
            if !path.exists() {
                return Err(format!("{}: no such file or directory", path.display()));
            }
            Some(real_path(&path).map_err(|e| format!("{}: {e}", path.display()))?)
        }
        _ => return Err("too many arguments; see --help".into()),
    };
    let ide = ide.map_or_else(|| newest(installed::all(user), None), Ok)?;
    Ok((ide, project))
}

/// The newest IDE of a product. Without a name there must be only one product.
fn newest(mut all: Vec<Installed>, name: Option<&str>) -> Result<Installed, String> {
    let code = name.and_then(find_product).map(|p| p.code);
    all.retain(|i| i.supported && name.is_none_or(|n| code.map_or(plain(&i.name) == plain(n), |c| c == i.code)));
    if let Some(other) = all.iter().find(|i| i.code != all[0].code) {
        return Err(format!("both {} and {} are installed; name one: ide start IDE [PROJECT]", all[0].name, other.name));
    }
    let build = |i: &Installed| i.build.split('.').map(|n| n.parse().unwrap_or(0)).collect::<Vec<u32>>();
    all.into_iter().max_by_key(build).ok_or_else(|| {
        let what = name.unwrap_or("JetBrains IDE");
        format!("no {what} 2026.1 or later is installed; name its directory, or get one with `redvig ide download`")
    })
}

/// The process that uses the settings of this IDE. One process at a time can,
/// so a second start would only hand its arguments over.
fn running(ide: &Installed, user: &Path) -> Option<u32> {
    let pid: u32 = fs::read_to_string(ide.config.join(".lock")).ok()?.trim().parse().ok()?;
    // A crash leaves the file behind, and the pid may be another program's now.
    if cfg!(windows) {
        let image = ide.launcher.as_ref()?.file_name()?.to_string_lossy().into_owned();
        let list = Command::new("tasklist").args(["/NH", "/FO", "CSV", "/FI", &format!("PID eq {pid}")]).output();
        let list = output(list).ok()?;
        return (list.contains(&format!("\"{pid}\"")) && list.contains(&image)).then_some(pid);
    }
    let program = if cfg!(target_os = "macos") {
        output(Command::new("/bin/ps").args(["-o", "comm=", "-p", &pid.to_string()]).output()).ok()?.into()
    } else {
        fs::read_link(format!("/proc/{pid}/exe")).ok()?
    };
    program.ancestors().filter_map(|p| Installed::at(p, user)).any(|i| i.config == ide.config).then_some(pid)
}

fn launch(ide: &Installed, project: Option<&Path>) -> Result<(), String> {
    if cfg!(target_os = "macos") {
        // The system starts it, so it is nobody's child. -n is how JetBrains documents it.
        let mut open = Command::new("/usr/bin/open");
        open.arg("-na").arg(ide.root());
        if let Some(project) = project {
            open.arg("--args").arg(project);
        }
        return output(open.stdin(Stdio::null()).output()).map(drop);
    }
    let set = |name: &str| std::env::var_os(name).is_some_and(|v| !v.is_empty());
    if cfg!(target_os = "linux") && !set("DISPLAY") && !set("WAYLAND_DISPLAY") {
        return Err("there is no display here (DISPLAY is not set)".into());
    }
    let launcher = ide.launcher.as_ref().filter(|l| l.is_file()).ok_or("it has no launcher")?;
    let mut command = Command::new(launcher);
    command.args(project).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    contain::detach(&mut command);
    let mut child = command.spawn().map_err(|e| format!("{}: {e}", launcher.display()))?;
    // An IDE that cannot run here ends at once.
    for _ in 0..30 {
        match child.try_wait() {
            Ok(Some(status)) if !status.success() => return Err(format!("it ended at once ({status})")),
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            _ => return Ok(()),
        }
    }
    // The MCP server lives on, and must not keep a zombie.
    std::thread::spawn(move || child.wait());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ide(dir: &Path, name: &str, code: &str, build: &str) -> Installed {
        let home = dir.join(format!("{code}-{build}"));
        fs::create_dir_all(&home).unwrap();
        let info = serde_json::json!({
            "name": name, "version": "1", "buildNumber": build, "productCode": code, "dataDirectoryName": code,
            "launch": [{ "launcherPath": "bin/run" }],
        });
        fs::write(home.join("product-info.json"), info.to_string()).unwrap();
        Installed::at(&home, dir).unwrap()
    }

    #[test]
    fn the_newest_of_one_product_and_no_guess_between_products() {
        let dir = std::env::temp_dir().join(format!("redvig-start-{}", std::process::id()));
        let all = |list: &[(&str, &str, &str)]| list.iter().map(|(n, c, b)| ide(&dir, n, c, b)).collect::<Vec<_>>();
        let idea = [("IntelliJ IDEA", "IU", "263.9.1"), ("IntelliJ IDEA", "IU", "263.10.1"), ("IntelliJ IDEA", "IU", "253.99.1")];
        assert_eq!(newest(all(&idea), None).ok().unwrap().build, "263.10.1");
        let two = [idea[0], ("Android Studio", "AI", "263.11.1")];
        assert!(newest(all(&two), None).err().unwrap().contains("name one"));
        assert_eq!(newest(all(&two), Some("idea")).ok().unwrap().build, "263.9.1");
        assert_eq!(newest(all(&two), Some("android-studio")).ok().unwrap().build, "263.11.1");
        assert!(newest(all(&idea[2..]), None).err().unwrap().contains("ide download"));
        assert!(newest(vec![], Some("rider")).err().unwrap().contains("no rider"));

        // A lock file of a dead process, and of a process that is no IDE.
        let one = ide(&dir, "IntelliJ IDEA", "IU", "263.9.1");
        assert!(running(&one, &dir).is_none());
        if one.config.starts_with(&dir) {
            fs::create_dir_all(&one.config).unwrap();
            for pid in [u32::MAX / 2, std::process::id()] {
                fs::write(one.config.join(".lock"), pid.to_string()).unwrap();
                assert!(running(&one, &dir).is_none());
            }
        }
        fs::remove_dir_all(&dir).unwrap();
    }
}
