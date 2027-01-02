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

. (Join-Path $PSScriptRoot 'pdf-encryption.ps1')

# Makes up bytes that are the same in every run.
function Get-Fixed([string]$name, [int]$count) {
    , (Get-Start $sha512.ComputeHash($latin.GetBytes($name)) $count)
}

# Algorithms 2 to 5 of ISO 32000-2, for revisions 2 to 4.
function New-Rev234($kind, [string]$user, [string]$owner, [byte[]]$id) {
    $revision, $length = $kind.R, $kind.Bytes
    $userBytes = Get-Padded (Get-PasswordBytes $user $revision)
    $hash = $md5.ComputeHash((Get-Padded (Get-PasswordBytes $owner $revision)))
    if ($revision -ge 3) { foreach ($i in 1..50) { $hash = $md5.ComputeHash($hash) } }
    $o = Invoke-Rounds (Get-Start $hash $length) $userBytes $revision

    $flags = [BitConverter]::GetBytes([int]$bans)
    $open = if ($kind.OpenMetadata) { [byte[]](255, 255, 255, 255) }
    $hash = $md5.ComputeHash((Join-Bytes $userBytes $o $flags $id $open))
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

# Encrypts a string or stream of the object with this number. Each has a vector of its own, unless
# two in the same object are of the same length.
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

# Finds the key of a file and what it has to say about its encryption.
function New-Lock([string]$name, $kind, [string]$user, [string]$owner, [byte[]]$id) {
    $lock = if ($kind.V -eq 5) {
        New-Rev56 $kind $user $owner $name
    } else {
        New-Rev234 $kind $user $owner $id
    }
    # Shorter keys are filled up for crypt filters, which no standard says.
    if ($kind.V -eq 4) { $lock.Key = Get-Start (Join-Bytes $lock.Key (New-Object byte[] 16)) 16 }
    $lock.Dict = "<< /Filter /Standard /V $($kind.V) /R $($kind.R) /Length $(8 * $kind.Bytes) " +
        "/P $bans $($kind.Filters) $($lock.Entries) >>"
    $lock
}

# Returns a string of the object with this number, encrypted.
function Get-String($lock, $kind, [int]$number, [string]$text) {
    '<' + (Get-Hex (Protect-Bytes $lock $kind $number $latin.GetBytes($text))) + '>'
}

# Returns a stream with these entries, whose data is already encrypted.
function Get-Stream([byte[]]$data, [string]$entries = '') {
    $head = "<< $entries/Length $($data.Length) >>`nstream`n"
    , (Join-Bytes $latin.GetBytes($head) $data $latin.GetBytes("`nendstream"))
}

# Writes a file with these objects, strings or bytes, which get their numbers from 1 on.
function Write-Pdf([string]$name, [object[]]$objects, [string]$trailer) {
    $file = New-Object IO.MemoryStream
    $write = { param([byte[]]$bytes) $file.Write($bytes, 0, $bytes.Length) }
    & $write $latin.GetBytes("%PDF-1.7`n")
    $entries = foreach ($number in 1..$objects.Count) {
        '{0:0000000000} 00000 n ' -f $file.Length
        $body = $objects[$number - 1]
        if ($body -is [string]) { $body = $latin.GetBytes($body) }
        & $write $latin.GetBytes("$number 0 obj`n")
        & $write $body
        & $write $latin.GetBytes("`nendobj`n")
    }
    $table = $file.Length
    $size = $objects.Count + 1
    & $write $latin.GetBytes("xref`n0 $size`n0000000000 65535 f `n" + ($entries -join "`n") +
        "`ntrailer`n<< /Size $size /Root 1 0 R /Encrypt 6 0 R$trailer >>`n" +
        "startxref`n$table`n%%EOF`n")
    [IO.File]::WriteAllBytes((Join-Path $Out "$name.pdf"), $file.ToArray())
}

function Get-IdEntry([byte[]]$id) {
    if ($id.Length) { " /ID [<$(Get-Hex $id)> <$(Get-Hex $id)>]" }
}

# Writes pages with text, an outline, page labels and links, all of it encrypted.
function New-LockedPdf(
    [string]$name, $kind, [string]$user, [string]$owner, [byte[]]$id = (Get-Fixed "$name id" 16)
) {
    $lock = New-Lock $name $kind $user $owner $id
    # 1 catalog, 2 page tree, 3 font, 4 and 5 outline, 6 encryption, then page and content by turns.
    $page = { param([int]$index) 7 + 2 * $index }
    $kids = (0..($Pages - 1) | ForEach-Object { "$(& $page $_) 0 R" }) -join ' '
    $title = Get-String $lock $kind 5 "Zur zweiten T${ue}r"
    $objects = New-Object Collections.Generic.List[object]
    $objects.Add('<< /Type /Catalog /Pages 2 0 R /Outlines 4 0 R ' +
        '/PageLabels << /Nums [0 << /S /r >>] >> >>')
    $objects.Add("<< /Type /Pages /Kids [$kids] /Count $Pages >>")
    $objects.Add('<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>')
    $objects.Add('<< /Type /Outlines /First 5 0 R /Last 5 0 R /Count 1 >>')
    $objects.Add("<< /Title $title /Parent 4 0 R /Dest [$(& $page 1) 0 R /Fit] >>")
    $objects.Add($lock.Dict)
    foreach ($index in 0..($Pages - 1)) {
        $number = & $page $index
        $links = if ($index -eq 0) {
            "/Annots [<< /Type /Annot /Subtype /Link /Rect [20 90 180 110] /Dest [$(& $page 1) 0 R /Fit] >> " +
            '<< /Type /Annot /Subtype /Link /Rect [20 60 180 80] ' +
            "/A << /S /URI /URI $(Get-String $lock $kind $number 'https://example.org/') >> >>]"
        }
        $objects.Add('<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 300] ' +
            "/Resources << /Font << /F 3 0 R >> >> /Contents $($number + 1) 0 R $links >>")
        # A black box as well, so that a picture of the page tells whether it has been drawn.
        $text = if ($index -eq 0) { "Gr${ue}n ist die T${ue}r" } else { "Seite $($index + 1)" }
        $content = "0 g 20 250 160 30 re f BT /F 12 Tf 20 200 Td ($text) Tj ET"
        $objects.Add((Get-Stream (Protect-Bytes $lock $kind ($number + 1) $latin.GetBytes($content))))
    }
    Write-Pdf $name $objects.ToArray() (Get-IdEntry $id)
}

# Writes a file of which only the attachment is encrypted.
function New-AttachmentPdf([string]$name, $kind) {
    $id = Get-Fixed "$name id" 16
    $lock = New-Lock $name $kind $user $owner $id
    $attached = Protect-Bytes $lock $kind 8 $latin.GetBytes('What is attached')
    $attached = Get-Stream $attached ('/Type /EmbeddedFile /Filter [/Crypt] ' +
        '/DecodeParms [<< /Name /StdCF >>] ')
    Write-Pdf $name @(
        '<< /Type /Catalog /Pages 2 0 R /Names << /EmbeddedFiles << /Names [(a.txt) 7 0 R] >> >> >>',
        '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
        '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 300] /Contents 4 0 R /Notes (On the page) >>',
        (Get-Stream $latin.GetBytes('0 g 20 250 160 30 re f')),
        'null',
        $lock.Dict,
        '<< /Type /Filespec /F (a.txt) /EF << /F 8 0 R >> >>',
        $attached
    ) (Get-IdEntry $id)
}

# Writes a file with all the exceptions that there are: other ciphers for strings than for streams,
# metadata that everybody can read, streams that name their cipher, and a signature.
function New-MixedPdf([string]$name, $kind) {
    $id = Get-Fixed "$name id" 16
    $lock = New-Lock $name $kind $user $owner $id
    $texts = $kind.Clone()
    $texts.Aes = $false
    $metadata = { param([string]$text) $latin.GetBytes("<rdf:RDF>$text</rdf:RDF>") }
    $protect = { param([int]$number, [byte[]]$data) , (Protect-Bytes $lock $kind $number $data) }
    Write-Pdf $name @(
        ('<< /Type /Catalog /Pages 2 0 R /Metadata 7 0 R /Open 10 0 R /Old 11 0 R ' +
            '/AcroForm << /Fields [<< /FT /Sig /V 5 0 R >>] >> >>'),
        '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
        ('<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 300] /Contents 4 0 R /Metadata 8 0 R ' +
            "/Notes $(Get-String $lock $texts 3 'On the page') " +
            '/Resources << /XObject << /X 9 0 R >> >> >>'),
        (Get-Stream (& $protect 4 $latin.GetBytes('0 g 20 250 160 30 re f /X Do'))),
        ('<< /Type /Sig /ByteRange [0 1 2 3] /Contents <30820001FF> ' +
            "/Reason $(Get-String $lock $texts 5 'To test it') >>"),
        $lock.Dict,
        (Get-Stream (& $metadata 'of the document') '/Type /Metadata '),
        (Get-Stream (& $metadata 'of the page') '/Type /Metadata '),
        (Get-Stream (& $protect 9 $latin.GetBytes('0 g 20 20 160 30 re f')) `
            '/Type /XObject /Subtype /Form /BBox [0 0 200 300] /Metadata 12 0 R '),
        (Get-Stream $latin.GetBytes('For everybody') '/Filter /Crypt '),
        (Get-Stream (Protect-Bytes $lock $texts 11 $latin.GetBytes('The old way')) `
            '/Filter [/Crypt] /DecodeParms [<< /Name /Old >>] '),
        (Get-Stream (& $protect 12 (& $metadata 'of the form')) '/Type /Metadata ')
    ) (Get-IdEntry $id)
}

# Writes three pages, and tells about each of them in all the places outside of it where that is
# possible. Everybody can read the metadata, which have a picture of the first page.
function New-BookPdf([string]$name, $kind) {
    $id = Get-Fixed "$name id" 16
    $lock = New-Lock $name $kind $user $owner $id
    $string = { param([int]$number, [string]$text) Get-String $lock $kind $number $text }
    # 1 catalog, 2 page tree, 3 font, 4 outline, 5 form, 6 encryption, 7 metadata, 8 structure, and
    # then for each page the page, its content, its bookmark, its field and its link.
    $first = { param([int]$index) 9 + 5 * $index }
    $all = { param([scriptblock]$each) (0..2 | ForEach-Object $each) -join ' ' }
    $objects = New-Object Collections.Generic.List[object]
    $names = & $all { "$(& $string 1 "Place $_") [$(& $first $_) 0 R /Fit]" }
    $objects.Add('<< /Type /Catalog /Pages 2 0 R /Outlines 4 0 R /AcroForm 5 0 R /Metadata 7 0 R ' +
        "/StructTreeRoot 8 0 R /Names << /Dests << /Names [$names] >> >> " +
        "/PageLabels << /Nums [0 << /S /D /P $(& $string 1 'Sheet ') >>] >> >>")
    $objects.Add("<< /Type /Pages /Kids [$(& $all { "$(& $first $_) 0 R" })] /Count 3 >>")
    $objects.Add('<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>')
    $objects.Add("<< /Type /Outlines /First $((& $first 0) + 2) 0 R /Last $((& $first 2) + 2) 0 R /Count 3 >>")
    $objects.Add("<< /Fields [$(& $all { "$((& $first $_) + 3) 0 R" })] >>")
    $objects.Add($lock.Dict)
    $objects.Add((Get-Stream $latin.GetBytes('<rdf:RDF><a:Title>For everybody</a:Title>' +
        '<a:Thumbnails>Picture 0</a:Thumbnails></rdf:RDF>') '/Type /Metadata /Subtype /XML '))
    $elements = & $all {
        "<< /S /Figure /Alt $(& $string 8 "Figure $_") /Pg $(& $first $_) 0 R /K 0 >>"
    }
    $objects.Add("<< /Type /StructTreeRoot /K [$elements] >>")
    foreach ($index in 0..2) {
        $page = & $first $index
        $objects.Add('<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 300] ' +
            "/Resources << /Font << /F 3 0 R >> >> /Contents $($page + 1) 0 R " +
            "/Annots [$($page + 3) 0 R $($page + 4) 0 R] >>")
        $content = "0 g 20 $(250 - 40 * $index) 160 30 re f BT /F 12 Tf 20 20 Td (Content $index) Tj ET"
        $objects.Add((Get-Stream (Protect-Bytes $lock $kind ($page + 1) $latin.GetBytes($content))))
        $beside = if ($index -gt 0) { "/Prev $($page - 3) 0 R " }
        if ($index -lt 2) { $beside += "/Next $($page + 7) 0 R " }
        $objects.Add("<< /Title $(& $string ($page + 2) "Chapter $index") /Parent 4 0 R $beside" +
            "/Dest $(& $string ($page + 2) "Place $index") >>")
        $objects.Add('<< /Type /Annot /Subtype /Widget /FT /Tx /Rect [20 100 180 120] ' +
            "/T $(& $string ($page + 3) "Field $index") /V $(& $string ($page + 3) "Value $index") >>")
        # Leads to the next page, and from the last one to the first.
        $objects.Add('<< /Type /Annot /Subtype /Link /Rect [20 60 180 80] ' +
            "/Dest $(& $string ($page + 4) "Place $(($index + 1) % 3)") >>")
    }
    Write-Pdf $name $objects.ToArray() (Get-IdEntry $id)
}

# Writes two pages with text, the first one of which is marked. The marking has a comment with a window
# of its own, and somebody has answered it.
function New-MarkedPdf([string]$name, $kind) {
    $id = Get-Fixed "$name id" 16
    $lock = New-Lock $name $kind $user $owner $id
    $string = { param([int]$number, [string]$text) Get-String $lock $kind $number $text }
    $content = {
        param([int]$number, [string]$text)
        $content = "0 g 20 250 160 30 re f BT /F 12 Tf 20 200 Td ($text) Tj ET"
        , (Get-Stream (Protect-Bytes $lock $kind $number $latin.GetBytes($content)))
    }
    $page = '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 300] /Resources << /Font << /F 3 0 R >> >> '
    $area = '/Rect [20 196 120 212] /QuadPoints [20 212 120 212 20 196 120 196]'
    $picture = Protect-Bytes $lock $kind 10 $latin.GetBytes('/G gs 1 1 0 rg 20 196 100 16 re f')
    Write-Pdf $name @(
        '<< /Type /Catalog /Pages 2 0 R >>',
        '<< /Type /Pages /Kids [4 0 R 5 0 R] /Count 2 >>',
        '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>',
        "$page /Contents 7 0 R /Annots [9 0 R 11 0 R 12 0 R] >>",
        "$page /Contents 8 0 R >>",
        $lock.Dict,
        (& $content 7 'What is marked'),
        (& $content 8 'What is not'),
        ("<< /Type /Annot /Subtype /Highlight $area /C [1 1 0] /F 4 /P 4 0 R /Popup 11 0 R " +
            "/T $(& $string 9 'The author') /Contents $(& $string 9 'The comment') " +
            '/AP << /N 10 0 R >> >>'),
        (Get-Stream $picture ("/Type /XObject /Subtype /Form /BBox [20 196 120 212] " +
            '/Resources << /ExtGState << /G << /BM /Multiply >> >> >> ')),
        '<< /Type /Annot /Subtype /Popup /Rect [130 150 190 212] /Parent 9 0 R >>',
        ('<< /Type /Annot /Subtype /Text /Rect [130 196 146 212] /F 2 /IRT 9 0 R ' +
            "/Contents $(& $string 12 'The answer') >>")
    ) (Get-IdEntry $id)
}

# Writes a page with a form: a field with text in it, two buttons of which one can be on, and some
# options to choose from.
function New-FormPdf([string]$name, $kind, [string]$user) {
    $id = Get-Fixed "$name id" 16
    $lock = New-Lock $name $kind $user $owner $id
    $string = { param([int]$number, [string]$text) Get-String $lock $kind $number $text }
    $widget = '<< /Type /Annot /Subtype /Widget /F 4 /MK << /BC [0 0 0] >>'
    $picture = {
        param([int]$number, [int]$width, [string]$content)
        , (Get-Stream (Protect-Bytes $lock $kind $number $latin.GetBytes($content)) (
            "/Type /XObject /Subtype /Form /BBox [0 0 $width 20] " +
            '/Resources << /Font << /Helv 3 0 R >> >> '))
    }
    $options = (@('First', 'Second', 'Third') | ForEach-Object { & $string 14 $_ }) -join ' '
    Write-Pdf $name @(
        '<< /Type /Catalog /Pages 2 0 R /AcroForm 5 0 R >>',
        '<< /Type /Pages /Kids [4 0 R] /Count 1 >>',
        '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>',
        ('<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 300] /Contents 7 0 R ' +
            '/Annots [8 0 R 11 0 R 12 0 R 14 0 R] >>'),
        ('<< /Fields [8 0 R 10 0 R 14 0 R] /DR << /Font << /Helv 3 0 R >> >> ' +
            "/DA $(& $string 5 '/Helv 12 Tf 0 g') >>"),
        $lock.Dict,
        (Get-Stream (Protect-Bytes $lock $kind 7 $latin.GetBytes('0 g 20 20 160 30 re f'))),
        ("$widget /Rect [20 250 180 270] /FT /Tx /T $(& $string 8 'name') " +
            "/TU $(& $string 8 'Your name') /V $(& $string 8 'Old value') /AP << /N 9 0 R >> >>"),
        (& $picture 9 160 '/Tx BMC q BT /Helv 12 Tf 0 g 2 6 Td (Old value) Tj ET Q EMC'),
        "<< /FT /Btn /Ff 49152 /T $(& $string 10 'side') /Kids [11 0 R 12 0 R] >>",
        "$widget /Parent 10 0 R /Rect [20 220 40 240] /AS /Off /AP << /N << /left 13 0 R >> >> >>",
        "$widget /Parent 10 0 R /Rect [50 220 70 240] /AS /Off /AP << /N << /right 13 0 R >> >> >>",
        (& $picture 13 20 'q BT /Helv 14 Tf 5 5 Td (X) Tj ET Q'),
        ("$widget /Rect [20 190 180 210] /FT /Ch /Ff 131072 /T $(& $string 14 'choice') " +
            "/Opt [$options] >>")
    ) (Get-IdEntry $id)
}

$filters = '/CF << /StdCF << /CFM /{0} /AuthEvent /DocOpen /Length {1} >> >> /StmF /StdCF /StrF /StdCF'
$rc4Short = @{ V = 1; R = 2; Bytes = 5 }
$rc4      = @{ V = 2; R = 3; Bytes = 16 }
$aes      = @{ V = 4; R = 4; Bytes = 16; Aes = $true; Filters = $filters -f 'AESV2', 16 }
$aesShort = @{ V = 4; R = 4; Bytes = 5; Aes = $true; Filters = $filters -f 'AESV2', 5 }
$aesLong5 = @{ V = 5; R = 5; Bytes = 32; Aes = $true; Filters = $filters -f 'AESV3', 32 }
$aesLong  = @{ V = 5; R = 6; Bytes = 32; Aes = $true; Filters = $filters -f 'AESV3', 32 }
$attached = @{ V = 4; R = 4; Bytes = 16; Aes = $true; Filters = '/CF << /StdCF << /CFM /AESV2 ' +
    '/AuthEvent /EFOpen /Length 16 >> >> /StmF /Identity /StrF /Identity /EFF /StdCF' }
$open     = @{ V = 4; R = 4; Bytes = 16; Aes = $true; OpenMetadata = $true
    Filters = ($filters -f 'AESV2', 16) + ' /EncryptMetadata false' }
$mixed    = @{ V = 4; R = 4; Bytes = 16; Aes = $true; OpenMetadata = $true
    Filters = '/CF << /StdCF << /CFM /AESV2 >> /Old << /CFM /V2 >> >> /StmF /StdCF /StrF /Old ' +
        '/EncryptMetadata false' }

New-Item -ItemType Directory -Force $Out | Out-Null
New-LockedPdf 'rc4-40' $rc4Short $user $owner
New-LockedPdf 'rc4-128' $rc4 $user $owner
New-LockedPdf 'aes-128' $aes $user $owner
New-LockedPdf 'aes-256-r5' $aesLong5 $user $owner
New-LockedPdf 'aes-256' $aesLong $user $owner
New-LockedPdf 'aes-128-short-key' $aesShort $user $owner
New-AttachmentPdf 'attachment' $attached
New-MixedPdf 'mixed' $mixed
New-BookPdf 'book' $open
# Programs do this if nobody has given them a password for the owner.
New-LockedPdf 'rc4-128-same' $rc4 $user $user
New-LockedPdf 'aes-256-same' $aesLong $user $user
New-MarkedPdf 'rc4-128-marked' $rc4
New-MarkedPdf 'aes-256-r5-marked' $aesLong5
# These open without a password. The first one forbids annotations, and the second one all changes.
$all  = $bans
$bans = $all - 32
New-LockedPdf 'aes-128-no-notes' $aes '' $owner
$bans = $all - 32 - 8 - 1024
New-LockedPdf 'aes-128-no-changes' $aes '' $owner
# These open without a password as well and forbid to change the pages. One has no `/ID`, which is a
# part of its key.
$bans = $all - 8 - 1024
New-LockedPdf 'rc4-128-open' $rc4 '' $owner @()
New-LockedPdf 'aes-256-open' $aesLong '' $owner
# The first one of these lets people fill in its form and nothing else, and the last one everything
# but that.
$bans = $all - 32 - 8 - 1024
New-FormPdf 'rc4-128-form' $rc4 ''
$bans = $all
New-FormPdf 'aes-128-form' $aes $user
$bans = $all - 32 - 256
New-FormPdf 'aes-256-form' $aesLong ''
Get-ChildItem $Out -Filter *.pdf | ForEach-Object { '{0,8}  {1}' -f $_.Length, $_.Name }
