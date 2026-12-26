# redvig-release: script=install.ps1 script-id=d3fa9993fa27a4d3482a1e9c0102c7d6e416ed3cc117d81b439935de8455fcaa
$ErrorActionPreference = 'Stop'
$ProgressPreferencePrev = $ProgressPreference
$ProgressPreference = 'SilentlyContinue'
try {
  & {

    Set-StrictMode -Version Latest
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

    $Version = '0.9.1-g1bbb94117a02'

    function Write-Log([string]$m) { [Console]::Error.WriteLine("$m") }
    function Fail([string]$m) { Write-Log "ERROR: $m"; exit 1 }

    # -- home resolution: USERPROFILE -> HOME -> GetFolderPath (so pwsh-on-Linux
    # test runs can locate it too). --
    $InstallRoot = $env:USERPROFILE
    if (-not $InstallRoot) { $InstallRoot = $env:HOME }
    if (-not $InstallRoot) { $InstallRoot = [Environment]::GetFolderPath('UserProfile') }
    if (-not $InstallRoot) { Fail 'cannot resolve user home (USERPROFILE/HOME/UserProfile all empty)' }

    $RedvigHome = Join-Path $InstallRoot '.redvig'
    $BinDir = Join-Path $RedvigHome 'bin'
    $BinariesDir = Join-Path $RedvigHome 'binaries'

    # -- platform detection (REDVIG_OS / REDVIG_CPU override both, for tests) --
    $os = $env:REDVIG_OS
    if (-not $os) { $os = 'windows' }
    $arch = $env:REDVIG_CPU
    if (-not $arch) {
      # PROCESSOR_ARCHITECTURE / PROCESSOR_ARCHITEW6432 are Windows-native env vars set on EVERY
      # PowerShell host (5.1 and 7.x) on every Windows build. Do NOT read
      # [RuntimeInformation]::OSArchitecture as the primary lookup: on the .NET Framework 4.6.x that
      # ships with base Windows 10 the property is missing entirely, and Set-StrictMode Latest turns
      # that into a hard PropertyNotFoundStrict abort. PROCESSOR_ARCHITEW6432 comes first because
      # WoW64 (32-bit PS on 64-bit Windows) sets PROCESSOR_ARCHITECTURE=x86 but exposes the real host
      # arch in ARCHITEW6432.
      $archRaw = $env:PROCESSOR_ARCHITEW6432
      if (-not $archRaw) { $archRaw = $env:PROCESSOR_ARCHITECTURE }
      if (-not $archRaw) {
        # Reached only on non-Windows (pwsh Core on Linux/macOS) where neither env var is set.
        # Guarded so a missing property in some future strict mode cannot re-introduce a hard abort.
        try { $archRaw = [System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString() }
        catch { Fail "cannot detect CPU architecture: PROCESSOR_ARCHITECTURE unset and RuntimeInformation lookup threw ($($_.Exception.Message))" }
      }
      switch -Regex ($archRaw) {
        '^(?i)ARM64$'       { $arch = 'arm64' }
        '^(?i)(AMD64|X64)$' { $arch = 'x64' }
        '^(?i)IA32$|^(?i)X86$' { $arch = 'x86' }
        default             { $arch = $archRaw }
      }
    }
    $platform = "$os-$arch"
    Write-Log "platform: $platform"

    # -- module table (baked at release time) --
$Table = @{
  'windows-x64' = @(
    @{ id = 'redvig'; version = '0.9.1-g1bbb94117a02'; url = 'https://github.com/jonnyzzz/redvig/releases/download/v0.9.1-g1bbb94117a02/redvig-0.9.1-g1bbb94117a02-windows-x64.zip'; sha256 = '3cd339cd2ac81ffe22e05336302deef1db3112d5885f87040014898c5625b550'; format = 'zip'; path = 'redvig.exe'; license = '' }
    @{ id = 'intellij'; version = '0.9.1-g1bbb94117a02'; url = 'https://github.com/jonnyzzz/redvig/releases/download/v0.9.1-g1bbb94117a02/redvig-intellij-0.9.1-g1bbb94117a02.zip'; sha256 = '0d7e139002ae855749215985f47c623924f59b5dae4381146b888f516a69aa7f'; format = 'zip'; path = 'redvig/lib/redvig.jar'; license = '' }
  )
  'windows-arm64' = @(
    @{ id = 'redvig'; version = '0.9.1-g1bbb94117a02'; url = 'https://github.com/jonnyzzz/redvig/releases/download/v0.9.1-g1bbb94117a02/redvig-0.9.1-g1bbb94117a02-windows-arm64.zip'; sha256 = 'c6f5602c9d8ec0162eb5518c4642a8459c9599ed4ec2e7ebcbc1ea789cdb21c2'; format = 'zip'; path = 'redvig.exe'; license = '' }
    @{ id = 'intellij'; version = '0.9.1-g1bbb94117a02'; url = 'https://github.com/jonnyzzz/redvig/releases/download/v0.9.1-g1bbb94117a02/redvig-intellij-0.9.1-g1bbb94117a02.zip'; sha256 = '0d7e139002ae855749215985f47c623924f59b5dae4381146b888f516a69aa7f'; format = 'zip'; path = 'redvig/lib/redvig.jar'; license = '' }
  )
}

    $mods = $Table[$platform]
    if ($null -eq $mods) { Fail "redvig does not support $os/$arch" }

    # -- home layout (the script owns binaries/ only; the core owns bin/) --
    New-Item -ItemType Directory -Force -Path $BinariesDir | Out-Null

    # -- sweep stale staging dirs older than 24 h --
    Get-ChildItem -Path $BinariesDir -Filter '.tmp.*' -ErrorAction SilentlyContinue |
      Where-Object { $_.LastWriteTime -lt (Get-Date).AddDays(-1) } |
      ForEach-Object { Remove-Item -Recurse -Force $_.FullName -ErrorAction SilentlyContinue }

    # -- per-module install --
    $absPaths = @{}
    foreach ($m in $mods) {
      $sha12 = $m.sha256.Substring(0, 12)
      $target = Join-Path $BinariesDir "$($m.id)-$platform-$($m.version)-$sha12"

      if (Test-Path $target) {
        Write-Log "already installed: $($m.id)-$platform-$($m.version)-$sha12"
        $absPaths[$m.id] = Join-Path $target $m.path
        continue
      }

      $tmpZip = Join-Path $BinariesDir ".tmp.$PID.$($m.id).zip"
      $tmpUnpack = Join-Path $BinariesDir ".tmp.$PID.$($m.id).unpack"
      Remove-Item -Recurse -Force $tmpZip, $tmpUnpack -ErrorAction SilentlyContinue
      New-Item -ItemType Directory -Force -Path $tmpUnpack | Out-Null

      Write-Log "downloading $($m.id) ($($m.url))..."
      Invoke-WebRequest -Uri $m.url -OutFile $tmpZip -UseBasicParsing -TimeoutSec 900
      $actual = (Get-FileHash -Algorithm SHA256 -Path $tmpZip).Hash.ToLowerInvariant()
      if ($actual -ne $m.sha256) { Fail "SHA-256 mismatch for $($m.id): expected $($m.sha256), got $actual" }
      Write-Log "SHA-256 verified: $($m.sha256)"

      Expand-Archive -Path $tmpZip -DestinationPath $tmpUnpack -Force

      $modulePath = Join-Path $tmpUnpack $m.path
      if (-not (Test-Path $modulePath)) { Fail "'$($m.path)' not found inside the $($m.id) archive" }

      # Publish the staging tree into its content-addressed target, tolerating a concurrent install
      # winning the race. [System.IO.Directory]::Move throws when the target exists (Move-Item would
      # nest the source inside it), so the losing copy is deleted and the winner's kept.
      try {
        [System.IO.Directory]::Move($tmpUnpack, $target)
      } catch {
        if (Test-Path $target) { Write-Log "another install finished first; using existing tree"; Remove-Item -Recurse -Force $tmpUnpack -ErrorAction SilentlyContinue }
        else { Fail "could not move unpacked tree into place: $target" }
      }
      Remove-Item -Force $tmpZip -ErrorAction SilentlyContinue

      Write-Log "installed $($m.id)-$platform-$($m.version)-$sha12"
      $absPaths[$m.id] = Join-Path $target $m.path
    }

    # -- hand off to the core with the module variables set only for that child --
    $coreId = 'redvig'
    if (-not $absPaths.ContainsKey($coreId)) { Fail "no core module ('redvig') was installed" }

    $modIds = @()
    $envNames = @{}
    $prevValues = @{}
    foreach ($m in $mods) {
      $modIds += $m.id
      $var = 'REDVIG_MODULE_' + ($m.id.ToUpper() -replace '-', '_')
      $envNames[$m.id] = $var
      $prevValues[$var] = [Environment]::GetEnvironmentVariable($var, 'Process')
    }

    Write-Log "registering redvig (redvig install redvig)..."
    $prevModules = $env:REDVIG_MODULES
    $prevScriptId = $env:REDVIG_INSTALL_SCRIPT_ID
    $exitCode = -1
    foreach ($m in $mods) {
      [Environment]::SetEnvironmentVariable($envNames[$m.id], $absPaths[$m.id], 'Process')
    }
    $env:REDVIG_MODULES = ($modIds -join ' ')
    # The script ID goes only to that one child; the generator fills the
    # literal in the same pass as the header, so the two always match.
    [Environment]::SetEnvironmentVariable('REDVIG_INSTALL_SCRIPT_ID', 'd3fa9993fa27a4d3482a1e9c0102c7d6e416ed3cc117d81b439935de8455fcaa', 'Process')
    try {
      $null | & $absPaths[$coreId] install redvig
      $exitCode = $LASTEXITCODE
    } finally {
      foreach ($var in $envNames.Values) {
        if ($prevValues[$var] -eq $null) { [Environment]::SetEnvironmentVariable($var, $null, 'Process') }
        else { [Environment]::SetEnvironmentVariable($var, $prevValues[$var], 'Process') }
      }
      if ($null -eq $prevModules) { [Environment]::SetEnvironmentVariable('REDVIG_MODULES', $null, 'Process') }
      else { $env:REDVIG_MODULES = $prevModules }
      if ($null -eq $prevScriptId) { [Environment]::SetEnvironmentVariable('REDVIG_INSTALL_SCRIPT_ID', $null, 'Process') }
      else { [Environment]::SetEnvironmentVariable('REDVIG_INSTALL_SCRIPT_ID', $prevScriptId, 'Process') }
    }
    if ($exitCode -ne 0) { Fail "'redvig install redvig' failed (exit $exitCode) - the launcher could not register itself" }

    # -- add the bin dir to this session's PATH (the install script owns no other PATH handling) --
    if (($env:PATH -split ';') -notcontains $BinDir) { $env:PATH = "$BinDir;$env:PATH" }
    Write-Log "redvig binary is ready."

  }
}
finally {
  # Restore the caller's progress preference so `irm | iex` leaves the session as it found it.
  $ProgressPreference = $ProgressPreferencePrev
}
