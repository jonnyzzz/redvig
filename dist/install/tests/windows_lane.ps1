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
# Inner mode:   windows_lane.ps1 -Inner -ShellName <'powershell.exe'|'pwsh'> -InstallUrl <url> -InstallPs1 <path> -Version <v>
#
# The driver captures the inner process's stdout/stderr and re-prints it, so
# an inner failure is never silent in the lane log.
[CmdletBinding(DefaultParameterSetName = 'Driver')]
param(
  [Parameter(Mandatory = $true, ParameterSetName = 'Driver')] [string]$Installgen,
  [Parameter(Mandatory = $true, ParameterSetName = 'Driver')] [string]$RedvigExe,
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
  if (-not $launcherText.Contains("rem redvig launcher version: $Version")) { Fail "launcher version stamp missing or wrong: $launcherText" }
  if (-not $launcherText.Contains("rem redvig installer id: $ScriptId")) { Fail "launcher missing the script ID: $launcherText" }
  if (-not $launcherText.Contains("`r`n")) { Fail "launcher must be CRLF" }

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
  if (-not $launcherText.Contains("rem redvig installer id: $ScriptId")) { Fail "launcher lost the script ID after the direct install: $launcherText" }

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
    # Remove the inner-mode scratch root (temp profiles + logs).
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
  # Resolve the caller-passed installgen to an absolute path before invoking
  # it: PowerShell treats a bare relative path containing a separator (e.g.
  # "bazel-bin\cli\installgen.exe") as a module name and dies with
  # CouldNotAutoLoadModule ("The module 'bazel-bin' could not be loaded").
  $Installgen = (Resolve-Path -LiteralPath $Installgen -ErrorAction Stop).Path

  # 1. fixture zip (CI-built redvig.exe at the archive root, like the real release archive)
  $fixtureName = "redvig-$version-$platform.zip"
  $zipDir = Join-Path $workDir "zip"
  New-Item -ItemType Directory -Path $zipDir -Force | Out-Null
  Copy-Item -LiteralPath $RedvigExe -Destination (Join-Path $zipDir "redvig.exe") -Force
  $archivePath = Join-Path $fixtures $fixtureName
  Compress-Archive -Path (Join-Path $zipDir "redvig.exe") -DestinationPath $archivePath -CompressionLevel Optimal -ErrorAction Stop
  $hash = (Get-FileHash -Algorithm SHA256 -Path $archivePath).Hash.ToLowerInvariant()
  $size = (Get-Item -LiteralPath $archivePath).Length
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
    $psi.Arguments = "-NoProfile -ExecutionPolicy Bypass -File `"$scriptSelf`" -Inner -ShellName `"$cmd`" -InstallUrl `"$installUrl`" -InstallPs1 `"$installPs1`" -Version `"$version`" -ScriptId `"$scriptId`""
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
    if (-not $proc.WaitForExit(300000)) {
      $proc.Kill()
      $proc.WaitForExit()
      $innerTimedOut = $true
    }
    $innerOut = $proc.StandardOutput.ReadToEnd()
    $innerErr = $proc.StandardError.ReadToEnd()
    if ($innerOut) { Write-Host $innerOut }
    if ($innerErr) { Write-Host $innerErr }
    if ($innerTimedOut) {
      Write-Host "[windows-lane] $cmd inner mode did not exit within 5 minutes"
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
