# Downloads the PDFium build that matches the pdfium-render feature `pdfium_8179`
# into .pdfium/ at the workspace root. The checksum pins the exact binary.

$ErrorActionPreference = 'Stop'

$version = '8179'
$asset   = 'pdfium-win-x64.tgz'
$sha256  = '836a77c9053f624839c66010cddea7b675628a36b8831d2330178bb169d241b6'
$url     = "https://github.com/bblanchon/pdfium-binaries/releases/download/chromium/$version/$asset"

$root = Split-Path -Parent $PSScriptRoot
$dest = Join-Path $root '.pdfium'
$dll  = Join-Path $dest 'pdfium.dll'
# The DLL does not tell which build it is.
$mark = Join-Path $dest 'version.txt'

if ((Test-Path $dll) -and (Test-Path $mark) -and (Get-Content $mark -TotalCount 1) -eq $version) {
    Write-Output "PDFium $version already present: $dll"
    return
}

$tmp = Join-Path ([IO.Path]::GetTempPath()) "blatt-pdfium-$version"
New-Item -ItemType Directory -Force $tmp | Out-Null
$archive = Join-Path $tmp $asset

Invoke-WebRequest -Uri $url -OutFile $archive -UseBasicParsing
$actual = (Get-FileHash $archive -Algorithm SHA256).Hash.ToLower()
if ($actual -ne $sha256) {
    throw "Checksum mismatch for $asset`: expected $sha256, got $actual"
}

tar -xzf $archive -C $tmp
New-Item -ItemType Directory -Force $dest | Out-Null
Copy-Item (Join-Path $tmp 'bin\pdfium.dll') $dll
Copy-Item (Join-Path $tmp 'LICENSE') (Join-Path $dest 'LICENSE') -ErrorAction SilentlyContinue
Set-Content $mark $version -Encoding ascii
Remove-Item -Recurse -Force $tmp

Write-Output "PDFium $version installed: $dll"
