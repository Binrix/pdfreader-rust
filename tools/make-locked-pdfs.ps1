# Writes the encrypted PDF files that the tests open into crates/blatt-testkit/src/locked.
#
# One file for each kind of encryption that the PDF standard knows, all with the same two pages.
# Nothing here comes from Blatt or hayro: the hashes and AES are those of .NET, so that a mistake
# there cannot hide behind the same mistake here. Salts and vectors are fixed, so every run
# writes the same files.
#
# Usage:
#   tools\make-locked-pdfs.ps1                 write the files of the tests
#   tools\make-locked-pdfs.ps1 -Out C:\temp -Pages 300
#                                              write longer ones somewhere else, to try them out

param(
    [string]$Out = '',
    [int]$Pages = 2
)

$ErrorActionPreference = 'Stop'

if (-not $Out) {
    $Out = Join-Path (Split-Path -Parent $PSScriptRoot) 'crates\blatt-testkit\src\locked'
}

# This file is plain ASCII, because Windows PowerShell reads others by the settings of the system.
$ue    = [string][char]0xFC
$euro  = [string][char]0x20AC
$user  = "Schl${ue}ssel"
$owner = "Eigent${ue}mer 5 $euro"
# Everything but printing and copying.
$bans  = -4 - 4 - 16

$md5    = [Security.Cryptography.MD5]::Create()
$sha256 = [Security.Cryptography.SHA256]::Create()
$sha384 = [Security.Cryptography.SHA384]::Create()
$sha512 = [Security.Cryptography.SHA512]::Create()
$latin  = [Text.Encoding]::GetEncoding(28591)

[byte[]]$padding = 0x28, 0xBF, 0x4E, 0x5E, 0x4E, 0x75, 0x8A, 0x41, 0x64, 0x00, 0x4E, 0x56, 0xFF, 0xFA,
    0x01, 0x08, 0x2E, 0x2E, 0x00, 0xB6, 0xD0, 0x68, 0x3E, 0x80, 0x2F, 0x0C, 0xA9, 0xFE, 0x64, 0x53,
    0x69, 0x7A

# Joins byte arrays. The comma keeps PowerShell from taking the result apart.
function Join-Bytes {
    $all = New-Object IO.MemoryStream
    foreach ($part in $args) { $all.Write([byte[]]$part, 0, ([byte[]]$part).Length) }
    , $all.ToArray()
}

function Get-Start([byte[]]$bytes, [int]$count) {
    $start = New-Object byte[] $count
    [Array]::Copy($bytes, $start, $count)
    , $start
}

function Get-Hex([byte[]]$bytes) { [BitConverter]::ToString($bytes).Replace('-', '') }

# Makes up bytes that are the same in every run.
function Get-Fixed([string]$name, [int]$count) {
    , (Get-Start $sha512.ComputeHash($latin.GetBytes($name)) $count)
}

function Invoke-Rc4([byte[]]$key, [byte[]]$data) {
    $s = 0..255
    $j = 0
    foreach ($i in 0..255) {
        $j = ($j + $s[$i] + $key[$i % $key.Length]) -band 255
        $s[$i], $s[$j] = $s[$j], $s[$i]
    }
    $result = New-Object byte[] $data.Length
    $i = $j = 0
    for ($n = 0; $n -lt $data.Length; $n++) {
        $i = ($i + 1) -band 255
        $j = ($j + $s[$i]) -band 255
        $s[$i], $s[$j] = $s[$j], $s[$i]
        $result[$n] = $data[$n] -bxor $s[($s[$i] + $s[$j]) -band 255]
    }
    , $result
}

function Invoke-Aes([byte[]]$key, [byte[]]$iv, [byte[]]$data, [string]$mode, [string]$fill) {
    $aes = [Security.Cryptography.Aes]::Create()
    $aes.Mode = $mode
    $aes.Padding = $fill
    $aes.Key = $key
    $aes.IV = $iv
    , $aes.CreateEncryptor().TransformFinalBlock($data, 0, $data.Length)
}

# The encodings that the standard asks for: PDFDocEncoding up to revision 4, then UTF-8.
function Get-PasswordBytes([string]$password, [int]$revision) {
    if ($revision -ge 5) { return , [Text.Encoding]::UTF8.GetBytes($password) }
    # Of the characters used here, only the euro is somewhere else than in Latin 1.
    , $latin.GetBytes($password.Replace($euro, [string][char]0xA0))
}

function Get-Padded([byte[]]$password) { , (Get-Start (Join-Bytes $password $padding) 32) }

# Applies RC4 as often as the revision asks for, each time with another key.
function Invoke-Rounds([byte[]]$key, [byte[]]$data, [int]$revision) {
    $last = if ($revision -eq 2) { 0 } else { 19 }
    foreach ($round in 0..$last) {
        [byte[]]$changed = $key | ForEach-Object { $_ -bxor $round }
        $data = Invoke-Rc4 $changed $data
    }
    , $data
}

# Algorithms 2 to 5 of ISO 32000-2, for revisions 2 to 4.
function New-Rev234($kind, [string]$user, [string]$owner, [byte[]]$id) {
    $revision, $length = $kind.R, $kind.Bytes
    $userBytes = Get-Padded (Get-PasswordBytes $user $revision)
    $hash = $md5.ComputeHash((Get-Padded (Get-PasswordBytes $owner $revision)))
    if ($revision -ge 3) { foreach ($i in 1..50) { $hash = $md5.ComputeHash($hash) } }
    $o = Invoke-Rounds (Get-Start $hash $length) $userBytes $revision

    $flags = [BitConverter]::GetBytes([int]$bans)
    $hash = $md5.ComputeHash((Join-Bytes $userBytes $o $flags $id))
    if ($revision -ge 3) {
        foreach ($i in 1..50) { $hash = $md5.ComputeHash((Get-Start $hash $length)) }
    }
    $key = Get-Start $hash $length
    if ($revision -eq 2) {
        $u = Invoke-Rounds $key $padding $revision
    } else {
        $start = Invoke-Rounds $key $md5.ComputeHash((Join-Bytes $padding $id)) $revision
        $u = Join-Bytes $start (New-Object byte[] 16)
    }
    @{ Key = $key; Entries = "/O <$(Get-Hex $o)> /U <$(Get-Hex $u)>" }
}

# Algorithm 2.B of ISO 32000-2, and the plain hash that revision 5 had instead.
function Get-Hash56([byte[]]$password, [byte[]]$salt, [byte[]]$userString, [int]$revision) {
    $k = $sha256.ComputeHash((Join-Bytes $password $salt $userString))
    if ($revision -eq 5) { return , $k }
    for ($round = 0; ; $round++) {
        $once = Join-Bytes $password $k $userString
        $many = New-Object IO.MemoryStream
        foreach ($i in 1..64) { $many.Write($once, 0, $once.Length) }
        $e = Invoke-Aes (Get-Start $k 16) ([byte[]]$k[16..31]) $many.ToArray() 'CBC' 'None'
        $sum = 0
        foreach ($byte in $e[0..15]) { $sum += $byte }
        $k = switch ($sum % 3) {
            0 { , $sha256.ComputeHash($e) }
            1 { , $sha384.ComputeHash($e) }
            2 { , $sha512.ComputeHash($e) }
        }
        if ($round -ge 63 -and $e[-1] -le $round - 32) { return , (Get-Start $k 32) }
    }
}

# Algorithms 8 to 10 of ISO 32000-2, for revisions 5 and 6.
function New-Rev56($kind, [string]$user, [string]$owner, [string]$name) {
    $revision = $kind.R
    $key = Get-Fixed "$name key" 32
    $zeros = New-Object byte[] 16
    $none = New-Object byte[] 0
    # Returns the string that checks a password, and the key of the file encrypted with it.
    $lock = {
        param([string]$password, [string]$who, [byte[]]$userString)
        $bytes = Get-PasswordBytes $password $revision
        $checkSalt = Get-Fixed "$name $who check" 8
        $keySalt = Get-Fixed "$name $who key" 8
        $check = Get-Hash56 $bytes $checkSalt $userString $revision
        $between = Get-Hash56 $bytes $keySalt $userString $revision
        Join-Bytes $check $checkSalt $keySalt
        Invoke-Aes $between $zeros $key 'CBC' 'None'
    }
    $u, $ue = & $lock $user 'user' $none
    $o, $oe = & $lock $owner 'owner' $u
    $perms = Join-Bytes ([BitConverter]::GetBytes([int]$bans)) ([byte[]](255, 255, 255, 255)) `
        $latin.GetBytes('Tadb') (Get-Fixed "$name perms" 4)
    $perms = Invoke-Aes $key $zeros $perms 'ECB' 'None'
    @{
        Key     = $key
        Entries = "/O <$(Get-Hex $o)> /U <$(Get-Hex $u)> /OE <$(Get-Hex $oe)> " +
            "/UE <$(Get-Hex $ue)> /Perms <$(Get-Hex $perms)>"
    }
}

# Encrypts a string or stream of the object with this number.
function Protect-Bytes($lock, $kind, [int]$number, [byte[]]$data) {
    $iv = Get-Fixed "vector $number $($data.Length)" 16
    if ($kind.V -eq 5) {
        return , (Join-Bytes $iv (Invoke-Aes $lock.Key $iv $data 'CBC' 'PKCS7'))
    }
    $salt = if ($kind.Aes) { $latin.GetBytes('sAlT') } else { New-Object byte[] 0 }
    $numbers = [byte[]](($number -band 255), (($number -shr 8) -band 255), 0, 0, 0)
    $hash = $md5.ComputeHash((Join-Bytes $lock.Key $numbers $salt))
    $key = Get-Start $hash ([Math]::Min($lock.Key.Length + 5, 16))
    if ($kind.Aes) { return , (Join-Bytes $iv (Invoke-Aes $key $iv $data 'CBC' 'PKCS7')) }
    , (Invoke-Rc4 $key $data)
}

# Writes pages with text, an outline, page labels and links, all of it encrypted.
function New-LockedPdf([string]$name, $kind, [string]$user, [string]$owner) {
    $id = Get-Fixed "$name id" 16
    $lock = if ($kind.V -eq 5) {
        New-Rev56 $kind $user $owner $name
    } else {
        New-Rev234 $kind $user $owner $id
    }
    $file = New-Object IO.MemoryStream
    $offsets = New-Object Collections.Generic.List[int]
    $write = { param([byte[]]$bytes) $file.Write($bytes, 0, $bytes.Length) }
    $begin = {
        $offsets.Add([int]$file.Length)
        & $write $latin.GetBytes("$($offsets.Count) 0 obj`n")
    }
    $add = {
        param([string]$body)
        & $begin
        & $write $latin.GetBytes("$body`nendobj`n")
    }
    $string = {
        param([int]$number, [string]$text)
        '<' + (Get-Hex (Protect-Bytes $lock $kind $number $latin.GetBytes($text))) + '>'
    }
    & $write $latin.GetBytes("%PDF-1.7`n")

    # 1 catalog, 2 page tree, 3 font, 4 and 5 outline, 6 encryption, then page and content by turns.
    $page = { param([int]$index) 7 + 2 * $index }
    $kids = (0..($Pages - 1) | ForEach-Object { "$(& $page $_) 0 R" }) -join ' '
    & $add ('<< /Type /Catalog /Pages 2 0 R /Outlines 4 0 R ' +
        '/PageLabels << /Nums [0 << /S /r >>] >> >>')
    & $add "<< /Type /Pages /Kids [$kids] /Count $Pages >>"
    & $add '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>'
    & $add '<< /Type /Outlines /First 5 0 R /Last 5 0 R /Count 1 >>'
    & $add "<< /Title $(& $string 5 "Zur zweiten T${ue}r") /Parent 4 0 R /Dest [$(& $page 1) 0 R /Fit] >>"
    & $add ("<< /Filter /Standard /V $($kind.V) /R $($kind.R) /Length $(8 * $kind.Bytes) " +
        "/P $bans $($kind.Filters) $($lock.Entries) >>")
    foreach ($index in 0..($Pages - 1)) {
        $number = & $page $index
        $links = if ($index -eq 0) {
            "/Annots [<< /Type /Annot /Subtype /Link /Rect [20 90 180 110] /Dest [$(& $page 1) 0 R /Fit] >> " +
            '<< /Type /Annot /Subtype /Link /Rect [20 60 180 80] ' +
            "/A << /S /URI /URI $(& $string $number 'https://example.org/') >> >>]"
        }
        & $add ('<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 300] ' +
            "/Resources << /Font << /F 3 0 R >> >> /Contents $($number + 1) 0 R $links >>")
        # A black box as well, so that a picture of the page tells whether it has been drawn.
        $text = if ($index -eq 0) { "Gr${ue}n ist die T${ue}r" } else { "Seite $($index + 1)" }
        $content = "0 g 20 250 160 30 re f BT /F 12 Tf 20 200 Td ($text) Tj ET"
        $data = Protect-Bytes $lock $kind ($number + 1) $latin.GetBytes($content)
        & $begin
        & $write $latin.GetBytes("<< /Length $($data.Length) >>`nstream`n")
        & $write $data
        & $write $latin.GetBytes("`nendstream`nendobj`n")
    }
    $table = $file.Length
    $size = $offsets.Count + 1
    $entries = $offsets | ForEach-Object { '{0:0000000000} 00000 n ' -f $_ }
    $hex = Get-Hex $id
    & $write $latin.GetBytes("xref`n0 $size`n0000000000 65535 f `n" + ($entries -join "`n") +
        "`ntrailer`n<< /Size $size /Root 1 0 R /Encrypt 6 0 R /ID [<$hex> <$hex>] >>`n" +
        "startxref`n$table`n%%EOF`n")
    [IO.File]::WriteAllBytes((Join-Path $Out "$name.pdf"), $file.ToArray())
}

$filters = '/CF << /StdCF << /CFM /{0} /AuthEvent /DocOpen /Length {1} >> >> /StmF /StdCF /StrF /StdCF'
$rc4Short = @{ V = 1; R = 2; Bytes = 5 }
$rc4      = @{ V = 2; R = 3; Bytes = 16 }
$aes      = @{ V = 4; R = 4; Bytes = 16; Aes = $true; Filters = $filters -f 'AESV2', 16 }
$aesLong5 = @{ V = 5; R = 5; Bytes = 32; Aes = $true; Filters = $filters -f 'AESV3', 32 }
$aesLong  = @{ V = 5; R = 6; Bytes = 32; Aes = $true; Filters = $filters -f 'AESV3', 32 }

New-Item -ItemType Directory -Force $Out | Out-Null
New-LockedPdf 'rc4-40' $rc4Short $user $owner
New-LockedPdf 'rc4-128' $rc4 $user $owner
New-LockedPdf 'aes-128' $aes $user $owner
New-LockedPdf 'aes-256-r5' $aesLong5 $user $owner
New-LockedPdf 'aes-256' $aesLong $user $owner
# Programs do this if nobody has given them a password for the owner.
New-LockedPdf 'rc4-128-same' $rc4 $user $user
New-LockedPdf 'aes-256-same' $aesLong $user $user
Get-ChildItem $Out -Filter *.pdf | ForEach-Object { '{0,8}  {1}' -f $_.Length, $_.Name }
