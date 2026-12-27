<#
  Mekuri for Windows as a zip: dist\Mekuri-VERSION-windows-ARCH.zip, from the release build
  (`cargo build --release --locked -p pdfcraft -p pdfcraft-cli` first) and the OCR models.

    pwsh packaging\windows\mekuri-zip.ps1 -Version 0.1.0

  Inside, one folder: Mekuri.exe and mekuri-cli.exe, models\ beside them (where the app looks),
  and the licences. Unzip it anywhere and run Mekuri.exe; it isn't signed, so Windows asks first.
#>
param([Parameter(Mandatory = $true)][string]$Version, [string]$Arch = 'x86_64')
$ErrorActionPreference = 'Stop'
$Root = Resolve-Path (Join-Path $PSScriptRoot '..\..')
$Name = "Mekuri-$Version-windows-$Arch"
$Out = Join-Path $Root "dist\$Name\Mekuri"
if (Test-Path (Join-Path $Root "dist\$Name")) { Remove-Item -Recurse -Force (Join-Path $Root "dist\$Name") }
New-Item -ItemType Directory -Force -Path $Out | Out-Null
Copy-Item (Join-Path $Root 'target\release\pdfcraft.exe') (Join-Path $Out 'Mekuri.exe')
Copy-Item (Join-Path $Root 'target\release\pdfcraft-cli.exe') (Join-Path $Out 'mekuri-cli.exe')
Push-Location $Root
try { cargo xtask models (Join-Path $Out 'models'); if ($LASTEXITCODE -ne 0) { throw 'cargo xtask models failed' } } finally { Pop-Location }
foreach ($f in 'LICENSE-MIT', 'LICENSE-APACHE', 'NOTICE', 'ATTRIBUTION.md', 'README.md') { Copy-Item (Join-Path $Root $f) $Out }
# The embedded craft-fonts fonts' licences, when the build has them (CRAFT_FONTS_DIR), as
# licenses\fonts\OFL-<Family>.txt (packaging/font-licences.sh does the same for Linux and macOS).
if ($env:CRAFT_FONTS_DIR) {
  $Licences = Join-Path $Out 'licenses\fonts'
  New-Item -ItemType Directory -Force -Path $Licences | Out-Null
  foreach ($m in 'fonts\manifest.txt', 'fonts\simplified-chinese-manifest.txt') {
    $Manifest = Join-Path $env:CRAFT_FONTS_DIR $m
    if (-not (Test-Path $Manifest)) { continue }
    foreach ($line in Get-Content $Manifest) {
      if ($line.StartsWith('#')) { continue }
      $fields = $line -split ' \| '
      if ($fields.Count -lt 6) { continue }
      $family = $fields[0] -replace ' ', ''
      Copy-Item (Join-Path $env:CRAFT_FONTS_DIR $fields[5]) (Join-Path $Licences "OFL-$family.txt")
    }
  }
}
$Zip = Join-Path $Root "dist\$Name.zip"
if (Test-Path $Zip) { Remove-Item -Force $Zip }
Compress-Archive -Path $Out -DestinationPath $Zip
Write-Output $Zip
