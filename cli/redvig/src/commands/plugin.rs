//! `redvig install codex` and `redvig uninstall codex` (specs/cli/plugins.md): writes a folder with a marketplace
//! of one plugin, and lets Codex install it. redvig never edits the settings of an agent.

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Raised when the files of a plugin change. The launcher in it always starts the current redvig.
const PLUGIN_VERSION: &str = "1.0.0";
const NAME: &str = "redvig@redvig";
const DESCRIPTION: &str = "Fast code search in large repositories: who uses a name, where it is declared, text and regex.";

/// Runs `codex`; says whether it succeeded, and what it printed.
pub type Run<'a> = &'a mut dyn FnMut(&[&str]) -> io::Result<(bool, String)>;

pub fn install(home: &Path, run: Run, err: &mut dyn Write) -> i32 {
    let folder = home.join("plugins").join("codex");
    // The user's own server of this name would answer beside ours, with the same tools. Codex also names the server
    // of an installed plugin: with our folder there, it is ours, and is renewed.
    if !folder.exists() && let Ok((true, _)) = run(&["mcp", "get", "redvig"]) {
        let _ = writeln!(err, "Codex already has an MCP server named redvig. The plugin has nothing more, so it is not installed.\nTo use the plugin instead: codex mcp remove redvig, then redvig install codex");
        return 0;
    }
    if let Err(e) = write(home, &folder) {
        let _ = writeln!(err, "redvig: install codex: cannot write {}: {e}", folder.display());
        return 1;
    }
    let path = folder.to_string_lossy();
    for args in [&["plugin", "marketplace", "add", &*path][..], &["plugin", "add", NAME]] {
        if !step(args, run, err) {
            return 1;
        }
    }
    let _ = writeln!(err, "The redvig plugin is installed in Codex. Start a new session to use it.");
    let _ = writeln!(err, "To remove it: redvig uninstall codex");
    0
}

pub fn uninstall(home: &Path, run: Run, err: &mut dyn Write) -> i32 {
    let folder = home.join("plugins").join("codex");
    if !folder.exists() {
        let _ = writeln!(err, "The redvig plugin is not installed in Codex.");
        return 0;
    }
    // The user may have removed the plugin in Codex: then only the marketplace is left.
    let plugin = run(&["plugin", "remove", NAME]);
    if !step(&["plugin", "marketplace", "remove", "redvig"], run, err) {
        if let Ok((false, text)) = plugin {
            let _ = writeln!(err, "{}", text.trim());
        }
        return 1;
    }
    if let Err(e) = std::fs::remove_dir_all(&folder) {
        let _ = writeln!(err, "redvig: uninstall codex: cannot delete {}: {e}", folder.display());
        return 1;
    }
    let _ = writeln!(err, "The redvig plugin is removed from Codex.");
    0
}

fn step(args: &[&str], run: Run, err: &mut dyn Write) -> bool {
    let text = match run(args) {
        Ok((true, _)) => return true,
        Ok((false, text)) => text.trim().to_string(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => "codex is not on PATH".to_string(),
        Err(e) => e.to_string(),
    };
    let line: Vec<String> = args.iter().map(|a| if a.contains(' ') { format!("\"{a}\"") } else { a.to_string() }).collect();
    let _ = writeln!(err, "redvig: this command failed: codex {}\n{text}", line.join(" "));
    false
}

fn write(home: &Path, folder: &Path) -> io::Result<()> {
    let plugin = folder.join("redvig");
    let put = |path: PathBuf, text: &str| {
        std::fs::create_dir_all(path.parent().expect("a file in the folder"))?;
        std::fs::write(path, text)
    };
    let about = format!(r#""description": "{DESCRIPTION}""#);
    put(
        folder.join(".claude-plugin/marketplace.json"),
        &format!("{{\n  \"name\": \"redvig\",\n  {about},\n  \"owner\": {{\"name\": \"Eugene Petrenko\"}},\n  \"plugins\": [{{\"name\": \"redvig\", \"source\": \"./redvig\", {about}}}]\n}}\n"),
    )?;
    put(
        plugin.join(".claude-plugin/plugin.json"),
        &format!("{{\n  \"name\": \"redvig\",\n  \"version\": \"{PLUGIN_VERSION}\",\n  {about},\n  \"author\": {{\"name\": \"Eugene Petrenko\"}},\n  \"homepage\": \"https://redvig.dev/\",\n  \"repository\": \"https://github.com/jonnyzzz/redvig\"\n}}\n"),
    )?;
    // The server tells the model when to use its tools (tools/brief.rs). Codex passes that on. A skill does not
    // reach the model: it gets only the name of one.
    let launcher = home.join("bin").join(if cfg!(windows) { "redvig.cmd" } else { "redvig" });
    let config = serde_json::json!({ "mcpServers": { "redvig": { "type": "stdio", "command": launcher, "args": ["mcp"] } } });
    put(plugin.join(".mcp.json"), &format!("{config}\n"))?;
    Ok(())
}

/// `codex`, from the absolute directories of PATH: never from the working directory.
pub fn runner() -> impl FnMut(&[&str]) -> io::Result<(bool, String)> {
    let names: &[&str] = if cfg!(windows) { &[".exe", ".cmd"] } else { &[""] };
    let path = std::env::var_os("PATH").unwrap_or_default();
    let program = std::env::split_paths(&path)
        .filter(|dir| dir.is_absolute())
        .flat_map(|dir| names.iter().map(move |end| dir.join(format!("codex{end}"))))
        .find(|file| file.is_file());
    move |args| {
        let program = program.as_ref().ok_or(io::ErrorKind::NotFound)?;
        let out = Command::new(program).args(args).stdin(Stdio::null()).output()?;
        let text = [out.stdout, out.stderr].concat();
        Ok((out.status.success(), String::from_utf8_lossy(&text).into_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Installs or removes with a Codex that answers `fail` to the commands that start with one of these words.
    fn with(home: &Path, fail: &[&str], remove: bool) -> (i32, Vec<String>, String) {
        let (mut calls, mut err) = (Vec::new(), Vec::new());
        let mut run = |args: &[&str]| {
            let line = args.join(" ");
            let ok = !fail.iter().any(|f| line.starts_with(f));
            calls.push(line);
            Ok((ok, if ok { String::new() } else { "it did not work".to_string() }))
        };
        let code = if remove { uninstall(home, &mut run, &mut err) } else { install(home, &mut run, &mut err) };
        (code, calls, String::from_utf8(err).unwrap())
    }

    fn home(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("redvig-plugin-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn codex_gets_the_server() {
        let home = home("codex");
        let folder = home.join("plugins").join("codex");

        // The user's own server stays, and is not started twice.
        let (code, calls, err) = with(&home, &[], false);
        assert_eq!((code, calls), (0, vec!["mcp get redvig".to_string()]));
        assert!(err.contains("already has an MCP server named redvig"), "{err}");
        assert!(!folder.exists());

        let (code, calls, err) = with(&home, &["mcp get"], false);
        assert_eq!(code, 0, "{err}");
        assert_eq!(calls, ["mcp get redvig".to_string(), format!("plugin marketplace add {}", folder.display()), "plugin add redvig@redvig".into()]);
        for file in [".claude-plugin/marketplace.json", "redvig/.claude-plugin/plugin.json", "redvig/.mcp.json"] {
            let text = std::fs::read_to_string(folder.join(file)).unwrap();
            serde_json::from_str::<serde_json::Value>(&text).unwrap_or_else(|e| panic!("{file}: {e}"));
        }

        // Again: Codex now knows the server, which is ours.
        std::fs::remove_file(folder.join("redvig/.mcp.json")).unwrap();
        let (code, calls, err) = with(&home, &[], false);
        assert_eq!((code, calls.len()), (0, 2), "{err}");
        assert!(folder.join("redvig/.mcp.json").exists());

        // Removed in Codex already: only the marketplace is left.
        let (code, calls, err) = with(&home, &["plugin remove"], true);
        assert_eq!((code, calls), (0, vec!["plugin remove redvig@redvig".to_string(), "plugin marketplace remove redvig".into()]), "{err}");
        assert!(!folder.exists());
        assert_eq!(with(&home, &[], true).1, Vec::<String>::new());
    }

    #[test]
    fn a_failure_shows_the_command_and_its_words() {
        let home = home("fail");
        let (code, _, err) = with(&home, &["mcp get", "plugin add"], false);
        assert_eq!(code, 1);
        assert!(err.contains("codex plugin add redvig@redvig\nit did not work"), "{err}");
        std::fs::remove_dir_all(home).unwrap();
    }
}
