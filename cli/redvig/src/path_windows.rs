//! PATH registration on Windows (binary-contract §2, Windows branch):
//! the user's `HKCU\Environment\Path` is read unexpanded, the entry is
//! appended under the original type, and the change is broadcast. Never
//! `setx` (it truncates values at 1024 characters).

// Copyright 2025-2026 Eugene Petrenko (mcp@jonnyzzz.com); Copyright 2025-2026 JetBrains.
// Use of this source code is governed by the Apache 2.0 license.
// Adapted from mcp-steroid's BinLauncher.kt (Apache-2.0) — modified for the Rust core.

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

/// The opt-out registrar used only when `REDVIG_NO_PATH_REGISTRATION` is set.
/// That variable is a test-only seam (see `commands/mod.rs` and the README);
/// it is not a supported user flag. Does nothing.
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
/// value is read unexpanded and kept in its raw form; empty segments and any
/// segment resolving to the target bin dir (in any expanded or absolute
/// form) are dropped; the canonical entry is appended at the end and the
/// value is written back with its original type (the raw `%USERPROFILE%\...`
/// form for REG_EXPAND_SZ, the absolute path for REG_SZ and anything else).
/// The change is broadcast by setting a throwaway user variable to a
/// non-empty value and then removing it — deleting a variable that does not
/// exist does not reliably send `WM_SETTINGCHANGE`.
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
$target = $bin.TrimEnd('\')
$entries = @()
foreach ($segment in ($current -split ';')) {{
    if ([string]::IsNullOrWhiteSpace($segment)) {{ continue }}
    $expanded = [System.Environment]::ExpandEnvironmentVariables($segment.TrimEnd('\')).TrimEnd('\')
    if ($expanded -ieq $target) {{ continue }}
    $entries += $segment
}}
$entry = if ($kind -eq [Microsoft.Win32.RegistryValueKind]::ExpandString) {{
    $binLiteral
}} else {{
    $bin
}}
$new = (($entries + $entry) -join ';')
if ($new -eq $current) {{ exit 0 }}
$key.SetValue('Path', $new, $kind)
[Environment]::SetEnvironmentVariable('REDVIG_PATH_REFRESH', '1', 'User')
[Environment]::SetEnvironmentVariable('REDVIG_PATH_REFRESH', $null, 'User')
[Console]::Error.WriteLine('[redvig] registered ' + $entry + ' on the user PATH (open a new terminal to use it)')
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
    fn snippet_drops_duplicate_segments_before_appending() {
        let bin = Path::new("C:\\Users\\tester\\.redvig\\bin");
        let script = path_register_script(bin);
        // Segments are dropped when they resolve to the target dir in any
        // expanded form, so a second entry is never appended.
        assert!(script.contains("ExpandEnvironmentVariables"), "{script}");
        assert!(script.contains("-ieq $target"), "{script}");
        assert!(script.contains("exit 0"), "{script}");
    }

    #[test]
    fn snippet_contains_all_four_steps() {
        let bin = Path::new("C:\\Users\\tester\\.redvig\\bin");
        let script = path_register_script(bin);
        assert!(script.contains("DoNotExpandEnvironmentNames"), "{script}");
        assert!(script.contains("GetValueKind"), "{script}");
        assert!(script.contains("SetValue('Path'"), "{script}");
        assert!(script.contains("SetEnvironmentVariable('REDVIG_PATH_REFRESH', '1', 'User')"), "{script}");
        assert!(script.contains("SetEnvironmentVariable('REDVIG_PATH_REFRESH', $null, 'User')"), "{script}");
        assert!(!script.contains("setx"), "{script}");
    }
}
