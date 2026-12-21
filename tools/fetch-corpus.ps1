# Downloads the test corpus listed in corpus/sources.tsv into corpus/.
# Every file is pinned by its SHA-256, so a changed upstream file fails loudly
# instead of silently shifting the comparison results.
#
# Usage:
#   tools\fetch-corpus.ps1                 fetch all missing files
#   tools\fetch-corpus.ps1 -Category scan  fetch one category only
#   tools\fetch-corpus.ps1 -PrintHashes    accept '-' as hash and print what was downloaded
#                                          (only for adding new entries to the list)

param(
    [string]$Category = '',
    [switch]$PrintHashes
)

$ErrorActionPreference = 'Stop'
# Windows PowerShell 5.1 renders the progress bar per chunk, which slows downloads tenfold.
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$root    = Split-Path -Parent $PSScriptRoot
$corpus  = Join-Path $root 'corpus'
$list    = Join-Path $corpus 'sources.tsv'
# Wikimedia rejects requests without a descriptive User-Agent.
$agent   = 'blatt-corpus-fetch/0.1 (PDF renderer test corpus)'

function Get-Sha256([string]$path) {
    (Get-FileHash $path -Algorithm SHA256).Hash.ToLower()
}

function Read-Entries {
    Get-Content -Encoding UTF8 $list |
        Where-Object { $_ -and -not $_.StartsWith('#') } |
        ForEach-Object {
            $f = $_ -split "`t"
            if ($f.Count -ne 5) { throw "Malformed line in sources.tsv: $_" }
            [pscustomobject]@{ Name = $f[0]; Category = $f[1]; License = $f[2]; Sha256 = $f[3]; Source = $f[4] }
        }
}

# Derived files are damaged on purpose; building them locally from a pinned
# source keeps their license identical to the source's.
function New-DerivedFile([string]$spec, [string]$target) {
    $op, $sourceName, $arg = $spec -split ':', 3
    $source = Join-Path $corpus "$sourceName.pdf"
    if (-not (Test-Path $source)) { throw "Derived file needs $sourceName.pdf, which is missing" }
    $bytes = [IO.File]::ReadAllBytes($source)
    switch ($op) {
        'truncate' {
            # Cuts the file to the given percentage, as an interrupted download would.
            $keep = [int][Math]::Floor($bytes.Length * [int]$arg / 100)
            $out = New-Object byte[] $keep
            [Array]::Copy($bytes, $out, $keep)
        }
        'shift' {
            # Inserts spaces after the header line so every xref offset points too early,
            # the typical damage from editors that rewrite a file without fixing the table.
            $n = [int]$arg
            $eol = [Array]::IndexOf($bytes, [byte]10)
            if ($eol -lt 0) { throw "$sourceName.pdf has no header line" }
            $out = New-Object byte[] ($bytes.Length + $n)
            [Array]::Copy($bytes, 0, $out, 0, $eol + 1)
            for ($i = 0; $i -lt $n; $i++) { $out[$eol + 1 + $i] = 32 }
            [Array]::Copy($bytes, $eol + 1, $out, $eol + 1 + $n, $bytes.Length - $eol - 1)
        }
        default { throw "Unknown derive operation '$op'" }
    }
    [IO.File]::WriteAllBytes($target, $out)
}

$entries = @(Read-Entries)
if ($Category) {
    $wanted = $entries | Where-Object { $_.Category -eq $Category }
    # Derived files need their sources even when those belong to another category.
    $sources = $wanted | Where-Object { $_.Source -notmatch '^https?://' } |
        ForEach-Object { ($_.Source -split ':')[1] }
    $entries = @($entries | Where-Object { $_.Category -eq $Category -or $sources -contains $_.Name })
}
# Downloads first, so derived files find their sources.
$entries = @($entries | Sort-Object { if ($_.Source -match '^https?://') { 0 } else { 1 } })

$tmp = Join-Path ([IO.Path]::GetTempPath()) 'blatt-corpus'
New-Item -ItemType Directory -Force $tmp | Out-Null
$failed = @()
$fetched = 0

foreach ($e in $entries) {
    $target = Join-Path $corpus "$($e.Name).pdf"
    if ((Test-Path $target) -and ($e.Sha256 -eq '-' -or (Get-Sha256 $target) -eq $e.Sha256)) {
        continue
    }
    $part = Join-Path $tmp "$($e.Name).pdf"
    try {
        if ($e.Source -match '^https?://') {
            # Wikimedia answers Invoke-WebRequest with 429 but serves curl, which ships with Windows 10 and later.
            & curl.exe --fail --silent --show-error --location --retry 3 --max-time 600 `
                --user-agent $agent --output $part $e.Source
            if ($LASTEXITCODE -ne 0) { throw "curl exited with code $LASTEXITCODE" }
        } else {
            New-DerivedFile $e.Source $part
        }
        $actual = Get-Sha256 $part
        if ($e.Sha256 -ne '-' -and $actual -ne $e.Sha256) {
            throw "checksum mismatch: expected $($e.Sha256), got $actual"
        }
        if ($e.Sha256 -eq '-' -and -not $PrintHashes) {
            throw "no checksum in sources.tsv; run with -PrintHashes to add one"
        }
        Move-Item -Force $part $target
        $fetched++
        if ($PrintHashes) { Write-Output "$($e.Name)`t$actual" }
    } catch {
        Remove-Item -Force -ErrorAction SilentlyContinue $part
        $failed += "$($e.Name): $($_.Exception.Message)"
    }
}

$total = ($entries | ForEach-Object { Join-Path $corpus "$($_.Name).pdf" } |
    Where-Object { Test-Path $_ } | Get-Item | Measure-Object Length -Sum).Sum
Write-Output ("{0} fetched, {1} of {2} present, {3:N1} MB" -f $fetched, ($entries.Count - $failed.Count), $entries.Count, ($total / 1MB))
if ($failed) {
    $failed | ForEach-Object { Write-Warning $_ }
    exit 1
}
