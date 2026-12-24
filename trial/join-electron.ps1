# Joins the parts beside this script, checks the SHA-256 and unpacks the Electron version.
#   .\join-electron.ps1 -Destination D:\SlopFactoryElectron
param([Parameter(Mandatory)][string]$Destination)
$ErrorActionPreference = 'Stop'

$name = 'slop-factory-electron.zip'
$parts = Get-ChildItem -LiteralPath $PSScriptRoot -File |
  Where-Object Name -Match "^$([regex]::Escape($name))\.\d\d$" | Sort-Object Name
if (-not $parts) { throw "There are no parts of $name in $PSScriptRoot." }

$target = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Destination)
if ((Test-Path -LiteralPath $target) -and (Get-ChildItem -LiteralPath $target -Force)) {
  throw "$target is not empty. Choose a new folder."
}
New-Item -ItemType Directory -Force -Path $target | Out-Null
$zip = Join-Path $target $name

$out = [IO.File]::Create($zip)
try {
  foreach ($part in $parts) {
    $in = [IO.File]::OpenRead($part.FullName)
    try { $in.CopyTo($out) } finally { $in.Dispose() }
  }
} finally { $out.Dispose() }

$expected = (Get-Content -LiteralPath (Join-Path $PSScriptRoot "$name.sha256") -Raw).Trim()
$actual = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash
if ($actual -ne $expected) {
  Remove-Item -LiteralPath $zip
  throw "The joined file is damaged: its SHA-256 is $actual, not $expected."
}
Add-Type -AssemblyName System.IO.Compression.FileSystem
[IO.Compression.ZipFile]::ExtractToDirectory($zip, $target)
Remove-Item -LiteralPath $zip
$exe = Join-Path $target 'slop-factory-electron\Slop Factory.exe'
"Checked and unpacked, from commit $((Get-Content -LiteralPath (Join-Path $PSScriptRoot 'COMMIT.txt') -Raw).Trim())."
"Start it with:  & '$exe' --data-dir=<folder> --port=<number>"
