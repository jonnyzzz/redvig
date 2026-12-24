# Windows native install-script lane (CI): runs the rendered install.ps1
# against a local HTTPS fixture (the CI-built redvig.exe packaged as a zip,
# served by python over the runner -- no real network) under BOTH
# powershell.exe 5.1 and pwsh 7. The fixture uses a test CA + server cert
# generated with openssl (same shape as the POSIX host fixtures), imported into
# LocalMachine\Root so Invoke-WebRequest trusts it. (A CurrentUser\Root import
# pops a modal security warning on a headless runner and waits forever; a
# LocalMachine import does not, provided the process is elevated -- we fail fast
# otherwise.) Checks: fresh install (launcher + ASCII + version stamp +
# --version via the documented cmd.exe form), idempotent re-run, PATH
# registry type preserved (REG_SZ and REG_EXPAND_SZ), and restoration of the
# user's registry + environment around the whole run.
#
# Driver mode:  windows_lane.ps1 -Installgen <path> -RedvigExe <path> -VersionFile <path> -TemplateSh <path> -TemplatePs <path>
# Inner mode:   windows_lane.ps1 -Inner -ShellName <'powershell.exe'|'pwsh'> -InstallUrl <url> -InstallPs1 <path> -Version <v> -FakeCore <path> -RedvigExe <path>
#
# The driver captures the inner process's stdout/stderr and re-prints it, so
# an inner failure is never silent in the lane log.
[CmdletBinding(DefaultParameterSetName = 'Driver')]
param(
  [Parameter(Mandatory = $true, ParameterSetName = 'Driver')] [string]$Installgen,
  [Parameter(Mandatory = $true, ParameterSetName = 'Driver')]
  [Parameter(Mandatory = $true, ParameterSetName = 'Inner')]
  [string]$RedvigExe,
  [Parameter(Mandatory = $true, ParameterSetName = 'Driver')]
  [Parameter(Mandatory = $true, ParameterSetName = 'Inner')]
  [string]$FakeCore,
  [Parameter(Mandatory = $true, ParameterSetName = 'Driver')] [string]$VersionFile,
  [Parameter(Mandatory = $true, ParameterSetName = 'Driver')] [string]$TemplateSh,
  [Parameter(Mandatory = $true, ParameterSetName = 'Driver')] [string]$TemplatePs,
  [Parameter(Mandatory = $true, ParameterSetName = 'Inner')] [switch]$Inner,
  [Parameter(Mandatory = $true, ParameterSetName = 'Inner')] [string]$ShellName,
  [Parameter(Mandatory = $true, ParameterSetName = 'Inner')] [string]$InstallUrl,
  [Parameter(Mandatory = $true, ParameterSetName = 'Inner')] [string]$InstallPs1,
  [Parameter(Mandatory = $true, ParameterSetName = 'Inner')] [string]$Version,
  [Parameter(Mandatory = $true, ParameterSetName = 'Inner')] [string]$ScriptId
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

# Throws instead of exiting: throwing from a try block always runs the finally
# block, so teardown (work dir cleanup, registry/CA restore, server shutdown)
# always runs -- regardless of where the failure occurs.
function Fail([string]$m) { Write-Error "FAIL: $m"; throw "FAIL: $m" }
function Step([string]$m) { Write-Host "[windows-lane] $m" }

# ============================================================================
# inner mode -- the shell under test
# ============================================================================
if ($Inner) {
  $id = [System.Guid]::NewGuid().ToString('N').Substring(0, 8)
  $tempRoot = Join-Path $env:TEMP "redvig-win-inner-$id"
  if (Test-Path -LiteralPath $tempRoot) { Remove-Item -Recurse -Force $tempRoot }
  New-Item -ItemType Directory -Path $tempRoot -Force | Out-Null
  $installLogDir = $tempRoot
  $exitCode = 0
  $cmdTemp = $null
  try {

  if ($PSVersionTable.PSVersion.Major -lt 7) {
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
  }

  function Invoke-Install {
    param([string]$Label)
    $cmdLine = "irm '$InstallUrl' | iex"
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $ShellName
    $psi.Arguments = "-NoProfile -ExecutionPolicy Bypass -Command `"$cmdLine`""
    $psi.UseShellExecute = $false
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.RedirectStandardInput = $true
    $proc = [System.Diagnostics.Process]::Start($psi)
    # Close stdin so a child that probes stdin (Read-Host, "press enter to
    # continue") gets EOF and aborts instead of hanging the lane.
    $proc.StandardInput.Close()
    if (-not $proc.WaitForExit(300000)) {
      $proc.Kill()
      $proc.WaitForExit()
      Fail "install ($Label) did not exit within 5 minutes"
    }
    $out = $proc.StandardOutput.ReadToEnd()
    $err = $proc.StandardError.ReadToEnd()
    $log = ($out, $err) -join "`n"
    return @{ ExitCode = $proc.ExitCode; Log = $log }
  }

  function Fresh-Home {
    param([string]$Name)
    $laneHome = Join-Path $tempRoot $Name
    New-Item -ItemType Directory -Path $laneHome -Force | Out-Null
    $env:USERPROFILE = $laneHome
    # HOME is read-only/constant on Windows hosts (powershell.exe 5.1 and
    # pwsh 7), so assigning it fails the whole lane; the install script
    # resolves the home from USERPROFILE first, so the Windows lane leans on
    # USERPROFILE alone. Use .NET platform detection -- the $env:OS variable
    # is not guaranteed to be set in the inner spawned process, and the guard
    # above silently failed closed (assigning HOME) on some runners.
    if ([System.Environment]::OSVersion.Platform -ne [System.PlatformID]::Win32NT) {
      $env:HOME = $laneHome
    }
    return $laneHome
  }

  function Write-PathSentinel([string]$Path, [string]$Kind) {
    $key = [Microsoft.Win32.RegistryKey]::OpenBaseKey('CurrentUser', 'Default').OpenSubKey('Environment', $true)
    if ($Kind -eq 'String') {
      $kind = [Microsoft.Win32.RegistryValueKind]::String
    } else {
      $kind = [Microsoft.Win32.RegistryValueKind]::ExpandString
    }
    $key.SetValue('Path', $Path, $kind)
  }

  function Get-PathEntry([string]$Regu) {
    $key = [Microsoft.Win32.RegistryKey]::OpenBaseKey('CurrentUser', 'Default').OpenSubKey('Environment')
    $kind = $key.GetValueKind('Path')
    $value = $key.GetValue('Path', $null, [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
    return @{ Kind = $kind; Value = $value }
  }

  # Every launcher written in this lane must be the fixed-size two-line file
  # from specs/distribution/launcher.md: 1024 bytes exactly, line 1 CRLF at
  # byte 256, line 2 starting at byte 256 and ending CRLF at byte 1024, pure
  # ASCII. Checked after every install and after every test-fabricated
  # replacement launcher below.
  function Assert-LauncherShape([string]$Path, [string]$Label) {
    if (-not (Test-Path -LiteralPath $Path -PathType Leaf)) { Fail "$Label : launcher missing: $Path" }
    $bytes = [System.IO.File]::ReadAllBytes($Path)
    if ($bytes.Length -ne 1024) { Fail "$Label : launcher is $($bytes.Length) bytes, expected 1024" }
    foreach ($b in $bytes) { if ($b -gt 127) { Fail "$Label : launcher is not pure ASCII" } }
    if ($bytes[254] -ne 13 -or $bytes[255] -ne 10) { Fail "$Label : line 1 must end with CRLF at byte 256" }
    if ($bytes[256] -ne 64) { Fail "$Label : line 2 must start at byte 256 ('@')" }
    if ($bytes[1022] -ne 13 -or $bytes[1023] -ne 10) { Fail "$Label : line 2 must end with CRLF at byte 1024" }
  }

  # ---- registry backup (the driver also restores; this is a belt and braces) -
  # (inner restores nothing itself; the driver restores the true original.)

  # ---- fresh install -------------------------------------------------------
  $laneHome = Fresh-Home "home-fresh"
  Step "fresh install ($ShellName)"
  $result = Invoke-Install "fresh"
  if ($result.ExitCode -ne 0) { Fail "fresh install failed (exit $($result.ExitCode)): $($result.Log)" }
  if ($result.Log -notmatch 'redvig binary is ready\.') { Fail "fresh install log must end with 'redvig binary is ready.': $($result.Log)" }

  $launcher = Join-Path $laneHome ".redvig\bin\redvig.cmd"
  if (-not (Test-Path -LiteralPath $launcher -PathType Leaf)) { Fail "launcher missing: $launcher" }
  $launcherBytes = [System.IO.File]::ReadAllBytes($launcher)
  foreach ($b in $launcherBytes) { if ($b -gt 127) { Fail "launcher is not pure ASCII" } }
  $launcherText = [System.IO.File]::ReadAllText($launcher)
  if (-not $launcherText.Contains("redvig launcher version: $Version ")) { Fail "launcher version stamp missing or wrong: $launcherText" }
  if (-not $launcherText.Contains("redvig installer id: $ScriptId")) { Fail "launcher missing the script ID: $launcherText" }
  if (-not $launcherText.Contains("`r`n")) { Fail "launcher must be CRLF" }
  Assert-LauncherShape $launcher "fresh launcher"

  # --version through the documented cmd.exe form --
  $psi = New-Object System.Diagnostics.ProcessStartInfo
  $psi.FileName = 'cmd.exe'
  $psi.Arguments = '/d /s /c ""' + $launcher + '" --version"' 
  $psi.UseShellExecute = $false
  $psi.RedirectStandardOutput = $true
  $psi.RedirectStandardInput = $true
  $proc = [System.Diagnostics.Process]::Start($psi)
  $proc.StandardInput.Close()
  if (-not $proc.WaitForExit(60000)) {
    $proc.Kill()
    $proc.WaitForExit()
    Fail "launcher --version did not exit within 60 seconds"
  }
  $versionOut = $proc.StandardOutput.ReadToEnd().Trim()
  if ($versionOut -ne $Version) { Fail "launcher --version = '$versionOut', expected '$Version'" }

  # -- the launcher passes on both modules: `ide` fails when it does not find the plugin's --
  $psi.Arguments = '/d /s /c ""' + $launcher + '" ide"'
  $proc = [System.Diagnostics.Process]::Start($psi)
  $proc.StandardInput.Close()
  $ideOut = $proc.StandardOutput.ReadToEnd()
  $proc.WaitForExit()
  if ($proc.ExitCode -ne 0 -or -not $ideOut.Contains("no IDE with the redvig plugin")) { Fail "launcher ide exited with $($proc.ExitCode): $ideOut" }

  # ---- idempotent re-run (same home) ----------------------------------------
  Step "re-run"
  $env:USERPROFILE = $laneHome
  $result = Invoke-Install "re-run"
  if ($result.ExitCode -ne 0) { Fail "re-run failed (exit $($result.ExitCode)): $($result.Log)" }
  if ($result.Log -notmatch 'already installed') { Fail "re-run must report 'already installed': $($result.Log)" }

  # ---- direct install re-run: the launcher keeps the script ID -------------
  Step "direct install (keeps the script ID)"
  $psi = New-Object System.Diagnostics.ProcessStartInfo
  $psi.FileName = 'cmd.exe'
  $psi.Arguments = '/d /s /c ""' + $launcher + '" install redvig"'
  $psi.UseShellExecute = $false
  $psi.RedirectStandardOutput = $true
  $psi.RedirectStandardError = $true
  $psi.RedirectStandardInput = $true
  $proc = [System.Diagnostics.Process]::Start($psi)
  $proc.StandardInput.Close()
  if (-not $proc.WaitForExit(60000)) {
    $proc.Kill()
    $proc.WaitForExit()
    Fail "direct install did not exit within 60 seconds"
  }
  $directOut = $proc.StandardOutput.ReadToEnd()
  $directErr = $proc.StandardError.ReadToEnd()
  if ($proc.ExitCode -ne 0) {
    Fail "direct install failed (exit $($proc.ExitCode)): $($directOut)$directErr"
  }
  $launcherText = [System.IO.File]::ReadAllText($launcher)
  if (-not $launcherText.Contains("redvig installer id: $ScriptId")) { Fail "launcher lost the script ID after the direct install: $launcherText" }
  Assert-LauncherShape $launcher "direct-install launcher"

  # ---- REG_SZ preserved: absolute entry, unchanged type --------------------
  Step "registry case: REG_SZ"
  $regHome = Fresh-Home "home-regsz"
  Write-PathSentinel "C:\Windows;C:\WINDOWS" "String"
  $env:USERPROFILE = $regHome
  $result = Invoke-Install "REG_SZ"
  if ($result.ExitCode -ne 0) { Fail "REG_SZ install failed (exit $($result.ExitCode)): $($result.Log)" }
  $now = Get-PathEntry "Path"
  if ($now.Kind -ne [Microsoft.Win32.RegistryValueKind]::String) { Fail "REG_SZ: registry type changed to $($now.Kind)" }
  $absEntry = Join-Path $regHome ".redvig\bin"
  if (($now.Value -split ';') -notcontains $absEntry) { Fail "REG_SZ: absolute entry '$absEntry' missing from: $($now.Value)" }

  # ---- REG_EXPAND_SZ preserved: %USERPROFILE% entry, unchanged type ---------
  Step "registry case: REG_EXPAND_SZ"
  $regHome2 = Fresh-Home "home-regexpand"
  Write-PathSentinel "%USERPROFILE%\TempTools" "ExpandString"
  $env:USERPROFILE = $regHome2
  $result = Invoke-Install "REG_EXPAND_SZ"
  if ($result.ExitCode -ne 0) { Fail "REG_EXPAND_SZ install failed (exit $($result.ExitCode)): $($result.Log)" }
  $now2 = Get-PathEntry "Path"
  if ($now2.Kind -ne [Microsoft.Win32.RegistryValueKind]::ExpandString) { Fail "REG_EXPAND_SZ: registry type changed to $($now2.Kind)" }
  $expandEntry = '%USERPROFILE%\.redvig\bin'
  if (($now2.Value -split ';') -notcontains $expandEntry) { Fail "REG_EXPAND_SZ: '$expandEntry' missing from: $($now2.Value)" }

  # ---- redvig.cmd launcher tests (Layer 4) ---------------------------------
  # The test-only fake core stands in for the real core: it prints its
  # arguments and the REDVIG_ environment, sleeps (REDVIG_FAKE_CORE_SLEEP_MS)
  # when asked to, records its start in the file named by
  # REDVIG_FAKE_CORE_STARTED_MARKER, and exits with the code in
  # REDVIG_FAKE_CORE_EXIT. The fake home is deliberately spaced (this temp
  # root itself contains a space) so the launcher's path with spaces is
  # exercised end to end.

  Step "redvig.cmd: fake-core launcher ($ShellName)"

  $cmdTemp = Join-Path $env:TEMP "redvig cmd $id"
  $fakeHome = Join-Path $cmdTemp "home-cmd"
  $redvigHome = Join-Path $fakeHome ".redvig"
  $fakeBinDir = Join-Path $redvigHome "bin"
  $fakeCoreDirName = "redvig-windows-x86_64-$Version-testfake"
  $fakeCoreDest = Join-Path (Join-Path $redvigHome "binaries") $fakeCoreDirName
  New-Item -ItemType Directory -Path $fakeBinDir -Force | Out-Null
  New-Item -ItemType Directory -Path $fakeCoreDest -Force | Out-Null
  Copy-Item -LiteralPath $FakeCore -Destination (Join-Path $fakeCoreDest "redvig.exe") -Force
  $fakeLauncher = Join-Path $fakeBinDir "redvig.cmd"

  # Install the fake core through the real binary (the same call the install
  # script makes). The binary reads the module table from the environment.
  $env:USERPROFILE = $fakeHome
  $env:REDVIG_MODULES = 'redvig'
  $env:REDVIG_MODULE_REDVIG = Join-Path $fakeCoreDest "redvig.exe"
  $env:REDVIG_INSTALL_SCRIPT_ID = $ScriptId
  $psi = New-Object System.Diagnostics.ProcessStartInfo
  $psi.FileName = $RedvigExe
  $psi.Arguments = 'install redvig'
  $psi.UseShellExecute = $false
  $psi.RedirectStandardInput = $true
  $psi.RedirectStandardOutput = $true
  $psi.RedirectStandardError = $true
  $proc = [System.Diagnostics.Process]::Start($psi)
  $proc.StandardInput.Close()
  if (-not $proc.WaitForExit(120000)) {
    $proc.Kill()
    $proc.WaitForExit()
    Fail "fake-core install redvig did not exit within 120 seconds"
  }
  $proc.StandardOutput.ReadToEnd() | Out-Null
  $fakeInstallErr = $proc.StandardError.ReadToEnd()
  if ($proc.ExitCode -ne 0) { Fail "fake-core install redvig failed (exit $($proc.ExitCode)): $fakeInstallErr" }
  Assert-LauncherShape $fakeLauncher "fake-core launcher"
  $fakeLauncherText = [System.IO.File]::ReadAllText($fakeLauncher)
  if (-not $fakeLauncherText.Contains("redvig launcher version: $Version ")) { Fail "fake-core launcher version stamp missing or wrong: $fakeLauncherText" }
  if (-not $fakeLauncherText.Contains("redvig installer id: $ScriptId")) { Fail "fake-core launcher missing the script ID: $fakeLauncherText" }

  # Runs the launcher the documented way: cmd.exe /d /e:on /v:off /s /c ""<launcher>" <args>"
  # (or the extensions-off form). The fake core prints the arguments it
  # received, so the test can check argument passthrough. Exit code must
  # pass through unchanged.
  function Invoke-LauncherCmd([string]$Launcher, [string]$ArgsText, [string]$EnvExit, [bool]$ExtensionsOff, [string]$Label) {
    $ext = 'on'
    if ($ExtensionsOff) { $ext = 'off' }
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = 'cmd.exe'
    $argsCore = ''
    if ($ArgsText -and $ArgsText.Length -gt 0) { $argsCore = ' ' + $ArgsText }
    $psi.Arguments = '/d /e:' + $ext + ' /v:off /s /c ""' + $Launcher + '"' + $argsCore + '"'
    $psi.UseShellExecute = $false
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.RedirectStandardInput = $true
    $env:REDVIG_FAKE_CORE_EXIT = $EnvExit
    try {
      $proc = [System.Diagnostics.Process]::Start($psi)
      $proc.StandardInput.Close()
      if (-not $proc.WaitForExit(90000)) {
        $proc.Kill()
        $proc.WaitForExit()
        Fail "$Label : launcher did not exit within 90 seconds"
      }
      $out = $proc.StandardOutput.ReadToEnd()
      $proc.StandardError.ReadToEnd() | Out-Null
    } finally {
      $env:REDVIG_FAKE_CORE_EXIT = $null
    }
    if ($proc.ExitCode -ne $EnvExit) { Fail "$Label : exit code $($proc.ExitCode), expected $EnvExit" }
    return $out
  }

  Step "redvig.cmd: exit code passthrough 0, 1, 42 ($ShellName)"
  $out0 = Invoke-LauncherCmd $fakeLauncher '"hello world"' 0 $false 'exit 0'
  if ($out0 -notmatch [regex]::Escape('ARG 0: hello world')) { Fail "exit 0 : the core did not receive the arguments: $out0" }
  Invoke-LauncherCmd $fakeLauncher '"hello world"' 1 $false 'exit 1' | Out-Null
  $out42 = Invoke-LauncherCmd $fakeLauncher '"hello world"' 42 $false 'exit 42'
  if ($out42 -notmatch [regex]::Escape('ARG 0: hello world')) { Fail "exit 42 : the core did not receive the arguments: $out42" }

  Step "redvig.cmd: extensions-off launcher (cmd.exe /e:off) ($ShellName)"
  $outOff = Invoke-LauncherCmd $fakeLauncher '"direct args"' 42 $true 'direct /e:off'
  if ($outOff -notmatch [regex]::Escape('ARG 0: direct args')) { Fail "direct /e:off : the core did not receive the arguments: $outOff" }

  # ---- replacement while the core sleeps (Layer 4, launcher bullet) ---------
  # The fake core sleeps 3 s when started through the launcher; while it is
  # inside the core, redvig.cmd is replaced four times (longer core dir +
  # longer version, then shorter, each with and without an installer ID).
  # The replacements are deliberately valid-shaped test launchers whose line 2
  # ends with a stray marker command: if the running cmd.exe fell through
  # into the replacement file it would create the marker (and exit 0), so the
  # check below catches it. Every launcher written here is checked at 1024
  # bytes with line 2 at byte 256.
  Step "redvig.cmd: launcher replaced while cmd.exe is inside the core ($ShellName)"
  $startedMarker = Join-Path $cmdTemp "started"
  $markerFile = Join-Path $cmdTemp "marker-stray.txt"
  if (Test-Path -LiteralPath $markerFile) { Remove-Item -Recurse -Force $markerFile }

  $env:REDVIG_FAKE_CORE_SLEEP_MS = '3000'
  $env:REDVIG_FAKE_CORE_STARTED_MARKER = $startedMarker
  $env:REDVIG_FAKE_CORE_EXIT = '42'

  $psi = New-Object System.Diagnostics.ProcessStartInfo
  $psi.FileName = 'cmd.exe'
  $psi.Arguments = '/d /e:on /v:off /s /c ""' + $fakeLauncher + '""'
  $psi.UseShellExecute = $false
  $psi.RedirectStandardInput = $true
  $oldProc = [System.Diagnostics.Process]::Start($psi)
  $oldProc.StandardInput.Close()

  $started = $false
  for ($i = 0; $i -lt 200; $i++) {
    if (Test-Path -LiteralPath $startedMarker -PathType Leaf) { $started = $true; break }
    Start-Sleep -Milliseconds 100
  }
  if (-not $started) {
    $oldProc.Kill()
    $oldProc.WaitForExit()
    Fail "the fake core never started (started-marker missing: $startedMarker)"
  }

  # The probe builder: a valid-shaped launcher (1024 bytes, line 2 at byte
  # 256, pure ASCII, CRLF) whose core dir + version are the given (deliberately
  # longer or shorter than the real install), with an installer ID optional,
  # and whose line 2 ends with a stray marker command.
  function Probe-Launcher([string]$Version, [string]$CoreDir, [string]$Id) {
    $line1 = '@setlocal EnableExtensions DisableDelayedExpansion& rem redvig launcher - managed by the redvig binary. Do not edit. redvig launcher version: ' + $Version
    if ($Id) { $line1 += ' redvig installer id: ' + $Id }
    if ($line1.Length -gt 254) { Fail "probe line 1 too long ($($line1.Length) bytes)" }
    $line1 = $line1.PadRight(254) + "`r`n"
    $rel = '..\binaries\' + $CoreDir + '\redvig.exe'
    $coreRef = '%~dp0' + $rel
    $rest = '& set "REDVIG_MODULES=redvig"'
    $rest += '& set "REDVIG_MODULE_REDVIG=' + $coreRef + '"'
    $rest += '& "' + $coreRef + '" %*'
    $rest += ' & echo stray-marker-created > "' + $markerFile + '"'
    $first = '@set "REDVIG_INSTALL_SCRIPT_ID="'
    $padding = 768 - 2 - $first.Length - $rest.Length
    if ($padding -lt 1) { Fail "probe line 2 too long (rest = $($rest.Length))" }
    $line2 = $first + (' ' * $padding) + $rest + "`r`n"
    $content = $line1 + $line2
    if ($content.Length -ne 1024) { Fail "probe is $($content.Length) bytes, expected 1024" }
    return [System.Text.Encoding]::ASCII.GetBytes($content)
  }

  $probeId = 'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa'
  $longCoreDir = ('redvig-windows-x86_64-0.2.0-' + ('extra-character-padding-' * 6)) -replace '-$', ''
  $shortCoreDir = 'redvig-windows-x86_64-0.1.0-abcdef1234567'
  $probeList = @(
    @{ V = '0.2.0-longer-version'; D = $longCoreDir; Id = $probeId; L = 'longer core dir + version, with ID' },
    @{ V = '0.2.0-longer-version'; D = $longCoreDir; Id = $null;    L = 'longer core dir + version, without ID' },
    @{ V = '0.1.0';                 D = $shortCoreDir; Id = $probeId; L = 'shorter core dir + version, with ID' },
    @{ V = '0.1.0';                 D = $shortCoreDir; Id = $null;    L = 'shorter core dir + version, without ID' }
  )
  foreach ($probe in $probeList) {
    $probeBytes = Probe-Launcher $probe.V $probe.D $probe.Id
    [System.IO.File]::WriteAllBytes($fakeLauncher, $probeBytes)
    Assert-LauncherShape $fakeLauncher "replacement launcher ($($probe.L))"
    Start-Sleep -Milliseconds 150
  }

  if (-not $oldProc.WaitForExit(90000)) {
    $oldProc.Kill()
    $oldProc.WaitForExit()
    Fail "the launcher cmd.exe never exited after the fake core slept through the replacement"
  }
  $env:REDVIG_FAKE_CORE_SLEEP_MS = $null
  $env:REDVIG_FAKE_CORE_STARTED_MARKER = $null
  $env:REDVIG_FAKE_CORE_EXIT = $null
  if ($oldProc.ExitCode -ne 42) { Fail "launcher cmd.exe exit code = $($oldProc.ExitCode), expected 42 (it must run nothing else afterwards)" }
  if (Test-Path -LiteralPath $markerFile) { Fail "the running cmd.exe fell through into the replacement launcher (marker file: $markerFile)" }
  Step "redvig.cmd: replacement test passed (exit 42, no stray command)"

  Step "done ($ShellName)"
  } catch {
    # Surface the failure in the lane log (the driver captures and re-prints
    # this), then let the finally block run (teardown); the exit code is
    # chosen from the error.
    $innerError = $_.Exception.Message
    if (-not $innerError) { $innerError = $_.ToString() }
    Write-Host "[windows-lane] inner mode failed: $innerError"
    $exitCode = 1
  } finally {
    # Remove the inner-mode scratch roots (temp profiles, logs, fake cores).
    if ($cmdTemp -and (Test-Path -LiteralPath $cmdTemp -PathType Container)) { Remove-Item -Recurse -Force $cmdTemp -ErrorAction SilentlyContinue }
    Remove-Item -Recurse -Force $tempRoot -ErrorAction SilentlyContinue
  }
  exit $exitCode
}

# ============================================================================
# driver mode -- build the fixture, serve it, run both shells, restore
# ============================================================================

# The registry cases touch the real HKCU\Environment\Path of the CI user --
# same opt-in contract as the CLI's real-registry test.
if ($env:REDVIG_CI_REAL_REGISTRY -ne '1') {
  Fail "REDVIG_CI_REAL_REGISTRY=1 is required -- the lane writes to the user's real PATH registry (backup/restore is not enough for a developer machine)"
}

$version = (Get-Content -Path $VersionFile -Raw).Trim()
if (-not $version) { Fail "empty version from $VersionFile" }
Step "version: $version"

$pyCmd = $null
foreach ($cand in @('python3', 'python')) {
  if (Get-Command $cand -ErrorAction SilentlyContinue) { $pyCmd = $cand; break }
}
if (-not $pyCmd) { Fail "python3/python not on PATH - needed to serve the fixture archive" }
Step "python: $pyCmd"

$platform = 'windows-x64'
$archRaw = $env:PROCESSOR_ARCHITEW6432
if (-not $archRaw) { $archRaw = $env:PROCESSOR_ARCHITECTURE }
if ($archRaw -match '(?i)^(arm64|aarch64)$') { $platform = 'windows-arm64' }
Step "platform: $platform"

$rootWork = Join-Path $env:TEMP ("redvig-win-driver-" + [System.Guid]::NewGuid().ToString('N').Substring(0, 8))
$workDir = Join-Path $rootWork "work"
$fixtures = Join-Path $workDir "fixtures"
New-Item -ItemType Directory -Path $fixtures -Force | Out-Null

$serverProc = $null
$backedUp = $false
$origPathValue = $null
$origPathKind = $null
$origPathExisted = $false
$testCaThumb = $null
$scriptSelf = $MyInvocation.MyCommand.Path

# registry backup (restored in finally)
$envKey = [Microsoft.Win32.RegistryKey]::OpenBaseKey('CurrentUser', 'Default').OpenSubKey('Environment', $false)
if ($envKey) {
  $origPathValue = $envKey.GetValue('Path', $null, [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
  try { $origPathKind = $envKey.GetValueKind('Path') } catch { $origPathKind = $null }
  $origPathExisted = $null -ne $origPathValue -and -not [string]::IsNullOrWhiteSpace($origPathValue)
}
$backedUp = $true
Step "registry backup done (existed: $origPathExisted)"

try {
  # Resolve the caller-passed installgen and fake core to an absolute path
  # before using them: PowerShell treats a bare relative path containing a
  # separator (e.g. "bazel-bin\cli\installgen.exe") as a module name and dies
  # with CouldNotAutoLoadModule ("The module 'bazel-bin' could not be loaded").
  $Installgen = (Resolve-Path -LiteralPath $Installgen -ErrorAction Stop).Path
  $FakeCore = (Resolve-Path -LiteralPath $FakeCore -ErrorAction Stop).Path
  $RedvigExe = (Resolve-Path -LiteralPath $RedvigExe -ErrorAction Stop).Path

  # 1. fixture zip (CI-built redvig.exe at the archive root, like the real release archive)
  $fixtureName = "redvig-$version-$platform.zip"
  $zipDir = Join-Path $workDir "zip"
  New-Item -ItemType Directory -Path $zipDir -Force | Out-Null
  Copy-Item -LiteralPath $RedvigExe -Destination (Join-Path $zipDir "redvig.exe") -Force
  $archivePath = Join-Path $fixtures $fixtureName
  Compress-Archive -Path (Join-Path $zipDir "redvig.exe") -DestinationPath $archivePath -CompressionLevel Optimal -ErrorAction Stop
  $hash = (Get-FileHash -Algorithm SHA256 -Path $archivePath).Hash.ToLowerInvariant()
  $size = (Get-Item -LiteralPath $archivePath).Length

  # The second module of a release: the same layout, with placeholders for the JARs.
  $ideDir = Join-Path $workDir "ide"
  New-Item -ItemType Directory -Path (Join-Path $ideDir "redvig\lib") -Force | Out-Null
  Set-Content -LiteralPath (Join-Path $ideDir "redvig\lib\redvig.jar") -Value "plugin"
  Set-Content -LiteralPath (Join-Path $ideDir "redvig-runtime.jar") -Value "runtime"
  $ideArchive = Join-Path $fixtures "redvig-intellij-$version.zip"
  Compress-Archive -Path (Join-Path $ideDir "*") -DestinationPath $ideArchive -ErrorAction Stop
  $ideHash = (Get-FileHash -Algorithm SHA256 -Path $ideArchive).Hash.ToLowerInvariant()
  $ideSize = (Get-Item -LiteralPath $ideArchive).Length
  Step "fixture archive: $fixtureName ($size bytes)"

  # 2. test CA + server cert via openssl (identical to the POSIX fixture lanes),
  # imported into LocalMachine\Root so Invoke-WebRequest trusts the chain.
  $opensslCmd = Get-Command openssl -ErrorAction SilentlyContinue
  if (-not $opensslCmd) { Fail "openssl not on PATH - needed to generate the test CA (install Git for Windows, or use a runner image that ships it)" }
  $caCrt = Join-Path $workDir "ca.crt"
  $caKey = Join-Path $workDir "ca.key"
  $serverCrt = Join-Path $workDir "server.crt"
  $serverKey = Join-Path $workDir "server.key"
  $serverCsr = Join-Path $workDir "server.csr"
  $extFile = Join-Path $workDir "server.ext"
  Set-Content -LiteralPath $extFile -Value "[san]`r`nsubjectAltName=IP:127.0.0.1`r`n" -Encoding ascii -NoNewline
  # openssl prints random-progress noise to stderr (the dots/plus signs).
  # Windows PowerShell 5.1 raises native-command stderr as error records that
  # throw under $ErrorActionPreference='Stop', and neither 2>$null nor
  # 2>&1 | Out-Null captures it (both are broken for native stderr on PS 5.1).
  # Run the native calls with a temporarily relaxed preference and keep the
  # $LASTEXITCODE checks as the real failure gate, matching the POSIX lanes
  # (>/dev/null 2>&1) with strict parsing otherwise intact.
  $prevErrPref = $ErrorActionPreference
  $ErrorActionPreference = 'SilentlyContinue'
  try {
    openssl req -x509 -newkey rsa:2048 -keyout $caKey -out $caCrt -days 1 -nodes -subj "/CN=redvig-test-ca" >$null
    $caExit = $LASTEXITCODE
    openssl req -newkey rsa:2048 -keyout $serverKey -out $serverCsr -nodes -subj "/CN=127.0.0.1" >$null
    $csrExit = $LASTEXITCODE
    openssl x509 -req -in $serverCsr -CA $caCrt -CAkey $caKey -CAcreateserial -out $serverCrt -days 1 -extensions san -extfile $extFile >$null
    $signExit = $LASTEXITCODE
  } finally {
    $ErrorActionPreference = $prevErrPref
  }
  if ($caExit -ne 0) { Fail "openssl CA generation failed (exit $caExit)" }
  if ($csrExit -ne 0) { Fail "openssl server CSR failed (exit $csrExit)" }
  if ($signExit -ne 0) { Fail "openssl signing failed (exit $signExit)" }
  $certFile = $serverCrt
  $keyFile = $serverKey
  # A LocalMachine import requires elevation. On a headless runner a
  # CurrentUser import pops a modal security warning and waits forever, so we
  # never fall back to it -- fail fast with a clear message instead.
  $isAdmin = ([System.Security.Principal.WindowsPrincipal][System.Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([System.Security.Principal.WindowsBuiltInRole]::Administrator)
  if (-not $isAdmin) { Fail "elevated process required to import the test CA into LocalMachine\Root (rerun the lane as Administrator)" }
  $importedCa = Import-Certificate -FilePath $caCrt -CertStoreLocation 'Cert:\LocalMachine\Root'
  $testCaThumb = ($importedCa | Select-Object -First 1).Thumbprint
  Step "test CA imported (LocalMachine\Root)"

  # 3. python ssl server over the fixtures dir
  $serverPy = Join-Path $workDir "server.py"
  $serverSrc = @"
import http.server, os, ssl, sys

workdir = sys.argv[1]
os.chdir(os.path.join(workdir, "fixtures"))
ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
ctx.load_cert_chain(certfile=os.path.join(workdir, "server.crt"), keyfile=os.path.join(workdir, "server.key"))

class Handler(http.server.SimpleHTTPRequestHandler):
    def log_message(self, *args):
        pass

listener = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
port = listener.server_address[1]
with open(os.path.join(workdir, "port"), "w") as f:
    f.write(str(port))
listener.socket = ctx.wrap_socket(listener.socket, server_side=True)
listener.serve_forever()
"@
  Set-Content -LiteralPath $serverPy -Value $serverSrc -NoNewline | Out-Null
  $serverProc = Start-Process -FilePath $pyCmd -ArgumentList @($serverPy, $workDir) -PassThru -WindowStyle Hidden
  $portFile = Join-Path $workDir "port"
  $port = $null
  for ($i = 0; $i -lt 100; $i++) {
    if (Test-Path -LiteralPath $portFile) {
      $raw = (Get-Content -LiteralPath $portFile -Raw).Trim()
      if ($raw -match '^\d+$') { $port = [int]$raw; break }
    }
    Start-Sleep -Milliseconds 100
  }
  if ($null -eq $port) { Fail "fixture server did not start" }
  Step "fixture server on 127.0.0.1:$port"

  # 4. modules.json -- all five platforms; only the host platform is real
  $extFor = @{
    'linux-x64'    = @{ ext = 'tar.gz'; path = 'redvig' }
    'linux-arm64'  = @{ ext = 'tar.gz'; path = 'redvig' }
    'macos-arm64'  = @{ ext = 'tar.gz'; path = 'redvig' }
    'windows-x64'  = @{ ext = 'zip'; path = 'redvig.exe' }
    'windows-arm64' = @{ ext = 'zip'; path = 'redvig.exe' }
  }
  $rows = @{}
  foreach ($key in $extFor.Keys) {
    $ext = $extFor[$key].ext
    $url = "https://127.0.0.1:$port/redvig-$version-$key.$ext"
    if ($key -eq $platform) {
      $rows[$key] = @(@{ id = 'redvig'; version = $version; url = $url; sha256 = $hash; size = $size; format = $ext; path = $extFor[$key].path })
    } else {
      $rows[$key] = @(@{ id = 'redvig'; version = $version; url = $url; sha256 = ('0' * 64); size = 0; format = $ext; path = $extFor[$key].path })
    }
    $rows[$key] += @{ id = 'intellij'; version = $version; url = "https://127.0.0.1:$port/redvig-intellij-$version.$ext"; sha256 = $ideHash; size = $ideSize; format = $ext; path = 'redvig/lib/redvig.jar' }
  }
  $modulesJson = Join-Path $workDir "modules.json"
  @{ platforms = $rows } | ConvertTo-Json -Depth 10 | Set-Content -LiteralPath $modulesJson -Encoding ascii

  # 5. render install.ps1 (install.sh rendered too, unchanged shape)
  $installSh = Join-Path $workDir "install.sh"
  $installPs1 = Join-Path $workDir "install.ps1"
  & $Installgen render --version $version --modules $modulesJson --template-sh $TemplateSh --template-ps $TemplatePs --out-sh $installSh --out-ps $installPs1
  if ($LASTEXITCODE -ne 0) { Fail "installgen render failed (exit $LASTEXITCODE)" }
  Step "rendered install.ps1 and install.sh"

  # Capture the script ID the way the POSIX lanes do (the render already
  # round-trips it): this is what the launcher must record after the install.
  $scriptId = (& $Installgen script-id $installPs1).Trim()
  if ($LASTEXITCODE -ne 0 -or -not $scriptId) {
    Fail "could not compute the script ID from the rendered install.ps1 (exit $LASTEXITCODE)"
  }
  Step "script ID: $scriptId"

  Copy-Item -LiteralPath $installPs1 -Destination (Join-Path $fixtures "install.ps1") -Force
  $installUrl = "https://127.0.0.1:$port/install.ps1"

  # 6. run both shells via the same script in inner mode
  $failedShell = $null
  foreach ($cmd in @('powershell.exe', 'pwsh')) {
    $cmdInfo = Get-Command $cmd -ErrorAction SilentlyContinue
    if (-not $cmdInfo) {
      Fail "missing required shell: $cmd"
    }
    Step "spawning $cmd (inner)"
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $cmdInfo.Source
    $psi.Arguments = "-NoProfile -ExecutionPolicy Bypass -File `"$scriptSelf`" -Inner -ShellName `"$cmd`" -InstallUrl `"$installUrl`" -InstallPs1 `"$installPs1`" -Version `"$version`" -ScriptId `"$scriptId`" -FakeCore `"$FakeCore`" -RedvigExe `"$RedvigExe`""
    $psi.UseShellExecute = $false
    $psi.RedirectStandardInput = $true
    # Capture the inner output so a silent inner failure is never invisible:
    # it is re-printed to the lane log on failure (the inner mode writes its
    # progress and the captured error here).
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $proc = [System.Diagnostics.Process]::Start($psi)
    # Close stdin: a child that waits on stdin must not hang the lane.
    $proc.StandardInput.Close()
    $innerTimedOut = $false
    if (-not $proc.WaitForExit(600000)) {
      $proc.Kill()
      $proc.WaitForExit()
      $innerTimedOut = $true
    }
    $innerOut = $proc.StandardOutput.ReadToEnd()
    $innerErr = $proc.StandardError.ReadToEnd()
    if ($innerOut) { Write-Host $innerOut }
    if ($innerErr) { Write-Host $innerErr }
    if ($innerTimedOut) {
      Write-Host "[windows-lane] $cmd inner mode did not exit within 10 minutes"
      $failedShell = $cmd
      break
    }
    if ($proc.ExitCode -ne 0) {
      Write-Host "[windows-lane] $cmd FAILED (exit $($proc.ExitCode))"
      $failedShell = $cmd
      break
    }
  }

  if ($failedShell) { Fail "$failedShell failed the install lane" }
} finally {
  if ($null -ne $serverProc) { Stop-Process -Id $serverProc.Id -Force -ErrorAction SilentlyContinue }
  Remove-Item -Recurse -Force $rootWork -ErrorAction SilentlyContinue -Confirm:$false
  if ($testCaThumb) {
    # Remove the test CA imported into the machine root store; it is not part of
    # the machine and must not outlive this run. -Confirm:$false so a stray
    # confirmation dialog cannot wait forever on a headless runner.
    try { Remove-Item "Cert:\LocalMachine\Root\$testCaThumb" -ErrorAction Stop -Confirm:$false }
    catch { Write-Host "[windows-lane] could not remove the test CA ($testCaThumb): $($_.Exception.Message)" }
  }
  if ($backedUp) {
    if ($origPathExisted) {
      if ($null -eq $origPathKind) {
        $kind = [Microsoft.Win32.RegistryValueKind]::ExpandString
      } else {
        $kind = $origPathKind
      }
      [Microsoft.Win32.RegistryKey]::OpenBaseKey('CurrentUser', 'Default').OpenSubKey('Environment', $true).SetValue('Path', $origPathValue, $kind) | Out-Null
    } else {
      [Microsoft.Win32.RegistryKey]::OpenBaseKey('CurrentUser', 'Default').OpenSubKey('Environment', $true).DeleteValue('Path', $false)
    }
    Step "registry restored"
  }
}

Step "OK: Windows native lane passed (powershell.exe 5.1 + pwsh 7)"
exit 0
