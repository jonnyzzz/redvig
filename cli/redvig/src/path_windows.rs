//! PATH registration on Windows (binary-contract §2, Windows branch):
//! the user's `HKCU\Environment\Path` is read unexpanded, the entry is
//! appended under the original type, and the change is broadcast. Never
//! `setx` (it truncates values at 1024 characters).

use std::path::Path;

/// The trait/fn behind the PowerShell snippet, so tests inject a fake and
/// CI can run the real one (env `REDVIG_CI_REAL_REGISTRY=1`).
pub trait PathRegistrar {
    /// Register `bin_dir` on the user PATH. `Ok(())` means the entry is in
    /// the registry (or already was). Errors are returned to the caller,
    /// which treats PATH problems as warnings.
    fn register(&self, bin_dir: &Path) -> Result<(), String>;
}

/// The real registry registrar: runs the PowerShell snippet defined below.
pub struct PowerShellRegistrar;

/// The opt-out registrar used only when `REDVIG_NO_PATH_REGISTRATION` is set
/// (tests and power users who manage the user PATH themselves). Does nothing.
pub struct NoPathRegistration;

impl PathRegistrar for NoPathRegistration {
    fn register(&self, _bin_dir: &Path) -> Result<(), String> {
        Ok(())
    }
}

impl PathRegistrar for PowerShellRegistrar {
    fn register(&self, bin_dir: &Path) -> Result<(), String> {
        let script = path_register_script(bin_dir);
        run_powershell(&script)
    }
}

/// The PowerShell snippet, built from the absolute bin dir (single-quoted
/// with embedded quotes doubled, the same shape the old devrig used). The
/// unexpanded read keeps the REG value's type and the raw text; the entry
/// is appended in that form (%USERPROFILE%\... for REG_EXPAND_SZ, the
/// absolute path for REG_SZ and anything else), and the write-back keeps
/// the original type. The change is broadcast via a `REDVIG_PATH_REFRESH`
/// user variable whose deletion sends `WM_SETTINGCHANGE`.
pub fn path_register_script(bin_dir: &Path) -> String {
    let bin_str = bin_dir.to_string_lossy().replace('\'', "''");
    let literal = format!("%USERPROFILE%\\{}\\bin", crate::home::HOME_DIR);
    format!(
        r#"$bin = '{bin_str}'
$binLiteral = '{literal}'
$key = [Microsoft.Win32.RegistryKey]::OpenBaseKey('CurrentUser', 'Default').OpenSubKey('Environment', $true)
$current = ''
$kind = $null
try {{
    $current = $key.GetValue('Path', '', [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
    if ($null -eq $current) {{ $current = '' }}
    $kind = $key.GetValueKind('Path')
}} catch {{
    $current = ''
    $kind = $null
}}
if ($null -eq $kind) {{
    $kind = [Microsoft.Win32.RegistryValueKind]::ExpandString
}}
$entries = @($current -split ';' | Where-Object {{ $_ -and $_.TrimEnd('\\') -ine '' }})
$hit = @($entries | Where-Object {{ $_.TrimEnd('\\') -ieq $binLiteral -or $_.TrimEnd('\\') -ieq $bin }})
if ($hit.Count -gt 0) {{ exit 0 }}
$entry = if ($kind -eq [Microsoft.Win32.RegistryValueKind]::ExpandString) {{
    $binLiteral
}} else {{
    $bin
}}
$new = (($entries + $entry) -join ';')
$key.SetValue('Path', $new, $kind)
[Environment]::SetEnvironmentVariable('REDVIG_PATH_REFRESH', $null, 'User')
[Console]::Error.WriteLine('[redvig] registered ' + $entry + ' on the user PATH (1 entry; open a new terminal to use it)')
"#
    )
}

/// Run the PowerShell snippet. stderr goes to the caller; stdout is
/// discarded (the MCP channel stays clean); stdin is null (never read).
fn run_powershell(script: &str) -> Result<(), String> {
    let status = std::process::Command::new("powershell")
        .arg("-NoProfile")
        .arg("-NonInteractive")
        .arg("-Command")
        .arg(script)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::inherit())
        .status()
        .map_err(|e| format!("could not start powershell: {e}"))?;
    if !status.success() {
        return Err(format!("powershell exited with code {:?}", status.code()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snippet_wraps_the_bin_dir_in_single_quotes() {
        let bin = Path::new("C:\\Users\\tester\\.redvig\\bin");
        let script = path_register_script(bin);
        assert!(script.contains("$bin = 'C:\\Users\\tester\\.redvig\\bin'"), "{script}");
        assert!(script.contains("%USERPROFILE%\\.redvig\\bin'"));
    }

    #[test]
    fn snippet_escapes_apostrophes_in_the_bin_dir() {
        let bin = Path::new("C:\\Users\\o'brien\\.redvig\\bin");
        let script = path_register_script(bin);
        assert!(script.contains("'C:\\Users\\o''brien\\.redvig\\bin'"), "{script}");
    }

    #[test]
    fn snippet_contains_all_four_steps() {
        let bin = Path::new("C:\\Users\\tester\\.redvig\\bin");
        let script = path_register_script(bin);
        assert!(script.contains("DoNotExpandEnvironmentNames"), "{script}");
        assert!(script.contains("GetValueKind"), "{script}");
        assert!(script.contains("SetValue('Path'"), "{script}");
        assert!(script.contains("SetEnvironmentVariable('REDVIG_PATH_REFRESH'"), "{script}");
        assert!(!script.contains("setx"), "{script}");
    }
}
