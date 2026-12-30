# The Linux job builds and unpacks the portable ZIP. Windows runs both programs from the same ZIP.
#
#   packaging\windows\portable.ps1 -Version 0.1.0 -BinDir target\x86_64-pc-windows-gnullvm\release
#   packaging\windows\portable.ps1 -Version 0.1.0 -Archive openarchistudio-0.1.0-windows-x64-portable.zip
#
# The zip is openarchistudio-<version>-windows-x64-portable.zip in the current folder (its name goes to PORTABLE in $GITHUB_ENV, in
# Actions). It isn't one of the files the updater looks for (`Target::asset_name`). Its settings still go to %APPDATA%\OpenArchiStudio,
# which needs no rights, and the updater only replaces the installer's copy in Program Files, so a portable copy is told of a
# newer version with a Download button.
param(
  [Parameter(Mandatory)][string]$Version,
  [Parameter(Mandatory, ParameterSetName = 'Build')][string]$BinDir,
  [Parameter(Mandatory, ParameterSetName = 'Check')][string]$Archive
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$name = "openarchistudio-$Version-windows-x64-portable"
$work = if ($env:RUNNER_TEMP) { $env:RUNNER_TEMP } else { [IO.Path]::GetTempPath() }
$licences = 'fonts\ibm-plex-sans\OFL.txt', 'fonts\ibm-plex-mono\OFL.txt'
if ($PSCmdlet.ParameterSetName -eq 'Check') {
  $zip = (Resolve-Path -LiteralPath $Archive).Path
} else {
  $bin = (Resolve-Path $BinDir).Path
  $stage = Join-Path (Join-Path $work ([guid]::NewGuid().ToString())) $name
  $zip = Join-Path (Get-Location) "$name.zip"

  New-Item -ItemType Directory $stage | Out-Null
  Copy-Item "$bin\OpenArchiStudio.exe", "$bin\openarchistudio-cli.exe", "$root\LICENSE-MIT", "$root\LICENSE-APACHE", "$root\NOTICE", "$root\README.md" $stage
  # The fonts' licence, where NOTICE says it is: fonts\ibm-plex-sans\OFL.txt and fonts\ibm-plex-mono\OFL.txt.
  foreach ($licence in $licences) {
    New-Item -ItemType Directory (Split-Path (Join-Path $stage $licence)) -Force | Out-Null
    Copy-Item (Join-Path $root "assets\$licence") (Join-Path $stage $licence)
  }
  Compress-Archive -Path $stage -DestinationPath $zip -Force
  Remove-Item -LiteralPath (Split-Path $stage) -Recurse -Force
  if ($env:GITHUB_ENV) { Add-Content -Path $env:GITHUB_ENV -Value "PORTABLE=$name.zip" }
}
# What a user gets: the zip opened in a folder of its own, and the programs in it run from there.
$opened = Join-Path $work ([guid]::NewGuid().ToString())
Expand-Archive $zip -DestinationPath $opened
$inside = Join-Path $opened $name
foreach ($file in @('OpenArchiStudio.exe', 'openarchistudio-cli.exe', 'LICENSE-MIT', 'LICENSE-APACHE', 'NOTICE', 'README.md') + $licences) {
  if (-not (Test-Path (Join-Path $inside $file))) { throw "expected $file in $name.zip" }
}
if (-not $IsWindows -and $PSVersionTable.PSEdition -eq 'Core') {
  Remove-Item -LiteralPath $opened -Recurse -Force
  Write-Host "Verified contents of $name.zip"
  return
}

Add-Type -Namespace Win32 -Name Shell -MemberDefinition '[DllImport("shell32.dll", CharSet = CharSet.Unicode)] public static extern int ExtractIconExW(string file, int index, IntPtr large, IntPtr small, int n);'
$icons = [Win32.Shell]::ExtractIconExW("$inside\OpenArchiStudio.exe", -1, [IntPtr]::Zero, [IntPtr]::Zero, 0)
if ($icons -ne 1) { throw "OpenArchiStudio.exe should carry one icon, not $icons" }
$said = & "$inside\openarchistudio-cli.exe" --version
if ($LASTEXITCODE -ne 0) { throw ('The unzipped CLI exited with 0x{0:X8}' -f $LASTEXITCODE) }
if ($said -ne "OpenArchiStudio CLI $Version") { throw "expected 'OpenArchiStudio CLI $Version' from the unzipped CLI, got '$said'" }
# The window's program has no console, so what it prints goes nowhere: its exit code is what says it ran.
$app = Start-Process "$inside\OpenArchiStudio.exe" -ArgumentList '--version' -WindowStyle Hidden -Wait -PassThru
if ($app.ExitCode -ne 0) { throw "the unzipped OpenArchiStudio.exe --version exited with $($app.ExitCode)" }
Remove-Item -LiteralPath $opened -Recurse -Force
Write-Host "ok: $name.zip runs from a folder it was unzipped into"
