# Opens changed PDF files with the PDF reader of Windows and compares them with the originals.
#
# Blatt reads and draws with hayro only. This is the second opinion: whatever Windows opens and
# draws the same way as before is not just right in the eyes of hayro. Nothing is installed for
# it and nothing leaves the computer.
#
# Usage:
#   cargo run --release -p blatt-pdf --example corpus -- check --out C:\temp\changed corpus
#   tools\check-with-windows.ps1 -Changed C:\temp\changed [-Corpus corpus]
#
# Files that need a password are opened with one of $Passwords. Windows does not know the latest
# encryption, revision 6.

param(
    [Parameter(Mandatory)][string]$Changed,
    [string]$Corpus = (Join-Path (Split-Path -Parent $PSScriptRoot) 'corpus'),
    # For the corpus, and for the files in crates\blatt-testkit\src\locked. This file is plain
    # ASCII, because Windows PowerShell reads others by the settings of the system.
    [string[]]$Passwords = @('view', "Schl$([char]0xFC)ssel"),
    [int]$Processes = 8,
    # Only for the processes that this script starts itself.
    [int]$Part = -1
)

$ErrorActionPreference = 'Stop'
$Changed = (Resolve-Path $Changed).Path
$Corpus  = (Resolve-Path $Corpus).Path

$checks = 'Highlight', 'Turn', 'Order', 'Rewrite', 'RewriteHighlight', 'RewriteOrder'

# Every file is opened seven times, so the work is shared among several processes.
if ($Part -lt 0) {
    $jobs = 0..($Processes - 1) | ForEach-Object {
        Start-Job -FilePath $PSCommandPath -ArgumentList $Changed, $Corpus, $Passwords, $Processes, $_
    }
    $rows = $jobs | Receive-Job -Wait -AutoRemoveJob | Sort-Object File
    '| File | Pages | ' + ($checks -join ' | ') + ' |'
    '|---|---:|' + '---|' * $checks.Count
    foreach ($row in $rows) {
        "| $($row.File) | $($row.Pages) | " + (($checks | ForEach-Object { $row.$_ }) -join ' | ') + ' |'
    }
    ''
    foreach ($check in $checks) {
        # Details in brackets are different for each file.
        $sums = $rows | Group-Object { $_.$check -replace ' \(.*' } | Sort-Object Count -Descending
        "${check}: " + (($sums | ForEach-Object { "$($_.Count) $($_.Name)" }) -join ', ')
    }
    return
}

Add-Type -AssemblyName System.Runtime.WindowsRuntime, System.Drawing
[void][Windows.Data.Pdf.PdfDocument, Windows.Data.Pdf, ContentType = WindowsRuntime]
[void][Windows.Storage.StorageFile, Windows.Storage, ContentType = WindowsRuntime]
[void][Windows.Storage.Streams.InMemoryRandomAccessStream, Windows.Storage.Streams, ContentType = WindowsRuntime]

# Compares pictures. PowerShell itself would take seconds for each.
Add-Type -TypeDefinition @'
public static class Pictures {
    // The area and color of the highlight in the example `corpus`, as blue, green and red.
    static readonly double[] Area = { 0.3, 0.4, 0.7, 0.5 };
    static readonly int[] Color = { 51, 230, 255 };

    /// Returns whether both are exactly the same.
    public static bool Same(byte[] a, byte[] b) {
        if (a.Length != b.Length) return false;
        for (int i = 0; i < a.Length; i++) if (a[i] != b[i]) return false;
        return true;
    }

    /// Returns how many pixels outside of the highlight have changed, how many inside are not
    /// the old ones multiplied with its color, and how many could be told apart at all.
    public static int[] Highlight(byte[] before, byte[] after, int width, int height) {
        int outside = 0, inside = 0, visible = 0;
        for (int y = 0; y < height; y++) for (int x = 0; x < width; x++) {
            int i = (y * width + x) * 4;
            double depth = System.Math.Min(
                System.Math.Min(x - Area[0] * width, Area[2] * width - x - 1),
                System.Math.Min(y - Area[1] * height, Area[3] * height - y - 1));
            bool changed = false, wrong = false, differs = false;
            for (int c = 0; c < 3; c++) {
                double want = before[i + c] * Color[c] / 255.0;
                changed |= System.Math.Abs(before[i + c] - after[i + c]) > 5;
                wrong |= System.Math.Abs(want - after[i + c]) > 5;
                differs |= System.Math.Abs(want - before[i + c]) > 5;
            }
            if (depth < -2 && changed) outside++;
            if (depth > 2 && wrong) inside++;
            if (depth > 2 && differs) visible++;
        }
        return new[] { outside, inside, visible };
    }
}
'@

# Windows PowerShell can only wait for the operations of Windows through .NET.
$waits = [System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {
    $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1
}
$waitForResult = $waits | Where-Object { $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1' }
$waitForEnd    = $waits | Where-Object { $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncAction' }

function Wait-Task($task) {
    if (-not $task.Wait(60000)) { throw 'takes too long' }
}

function Open-Pdf([string]$path) {
    $file = $waitForResult.MakeGenericMethod([Windows.Storage.StorageFile]).Invoke(
        $null, @([Windows.Storage.StorageFile]::GetFileFromPathAsync($path)))
    Wait-Task $file
    $wait = $waitForResult.MakeGenericMethod([Windows.Data.Pdf.PdfDocument])
    $pdf = $wait.Invoke($null, @([Windows.Data.Pdf.PdfDocument]::LoadFromFileAsync($file.Result)))
    try {
        Wait-Task $pdf
        return $pdf.Result
    } catch {
        $reason = $_
    }
    foreach ($password in $Passwords) {
        $pdf = $wait.Invoke($null, @(
            [Windows.Data.Pdf.PdfDocument]::LoadFromFileAsync($file.Result, $password)))
        try {
            Wait-Task $pdf
            return $pdf.Result
        } catch { }
    }
    throw $reason
}

# Draws a page 400 pixels wide and returns its size and the bytes of all pixels.
function Get-Picture($pdf, [int]$number) {
    $page    = $pdf.GetPage($number)
    $stream  = New-Object Windows.Storage.Streams.InMemoryRandomAccessStream
    $options = New-Object Windows.Data.Pdf.PdfPageRenderOptions
    $options.DestinationWidth = 400
    Wait-Task ($waitForEnd.Invoke($null, @($page.RenderToStreamAsync($stream, $options))))
    $bitmap = New-Object Drawing.Bitmap ([IO.WindowsRuntimeStreamExtensions]::AsStreamForRead($stream))
    $all    = New-Object Drawing.Rectangle 0, 0, $bitmap.Width, $bitmap.Height
    $bits   = $bitmap.LockBits($all, 'ReadOnly', 'Format32bppArgb')
    $bytes  = New-Object byte[] ($bits.Stride * $bitmap.Height)
    [Runtime.InteropServices.Marshal]::Copy($bits.Scan0, $bytes, 0, $bytes.Length)
    $bitmap.UnlockBits($bits)
    [pscustomobject]@{ Width = $bitmap.Width; Height = $bitmap.Height; Bytes = $bytes }
}

# Runs a check and turns errors into its result. Files that were not written say nothing, and
# `$pages` is 0 if Windows cannot even open the original.
function Test-File([string]$kind, [string]$name, [int]$pages, [scriptblock]$check) {
    $path = Join-Path $Changed "$kind-$name"
    if (-not (Test-Path -LiteralPath $path)) { return '-' }
    try {
        $pdf = Open-Pdf $path
    } catch {
        if ($pages) { return 'DOES NOT OPEN' }
        return 'neither opens'
    }
    if (-not $pages) { return "only the new one opens ($($pdf.PageCount) pages)" }
    if ($pdf.PageCount -ne $pages) { return "WRONG COUNT ($($pdf.PageCount))" }
    try { & $check $pdf } catch { "NO PICTURE ($($_.Exception.Message))" }
}

$unstable = 'opens, but Windows draws it differently each time'

function Compare-Pictures($before, $after, [bool]$isStable) {
    if ([Pictures]::Same($before.Bytes, $after.Bytes)) { return 'ok' }
    if ($isStable) { 'DIFFERS' } else { $unstable }
}

function Compare-Highlight($before, $after, [bool]$isStable) {
    if ($before.Bytes.Length -ne $after.Bytes.Length) { return 'WRONG SIZE' }
    $r = [Pictures]::Highlight($before.Bytes, $after.Bytes, $before.Width, $before.Height)
    if ($r[0] + $r[1] -gt 0) {
        if (-not $isStable) { return "$unstable ($($r[0] + $r[1]) pixels)" }
        return "DIFFERS ($($r[0]) outside, $($r[1]) inside)"
    }
    if ($r[2] -eq 0) { 'ok, invisible' } else { 'ok' }
}

$files = @(Get-ChildItem -LiteralPath $Corpus -Filter *.pdf | Sort-Object Name)
for ($i = $Part; $i -lt $files.Count; $i += $Processes) {
    $name = $files[$i].Name
    # Only files that Blatt can change.
    if (-not (Test-Path -LiteralPath (Join-Path $Changed "rewrite-$name"))) { continue }
    $row = [ordered]@{ File = $name; Pages = '' }
    try {
        $old = Open-Pdf $files[$i].FullName
    } catch {
        $kinds = 'highlight', 'turn', 'order', 'rewrite', 'rewrite-highlight', 'rewrite-order'
        for ($k = 0; $k -lt $kinds.Count; $k++) { $row[$checks[$k]] = Test-File $kinds[$k] $name 0 {} }
        [pscustomobject]$row
        continue
    }
    $count  = $old.PageCount
    $first  = Get-Picture $old 0
    $last   = Get-Picture $old ($count - 1)
    # Some pages come out a little different each time.
    $isFirstStable = [Pictures]::Same($first.Bytes, (Get-Picture $old 0).Bytes)
    $isLastStable  = [Pictures]::Same($last.Bytes, (Get-Picture $old ($count - 1)).Bytes)
    $without = [Math]::Max(1, $count - 1)

    $row.Pages     = $count
    $highlight     = { param($pdf) Compare-Highlight $first (Get-Picture $pdf 0) $isFirstStable }
    $order         = { param($pdf) Compare-Pictures $last (Get-Picture $pdf 0) $isLastStable }
    $row.Highlight = Test-File 'highlight' $name $count $highlight
    $row.Turn      = Test-File 'turn' $name $count {
        param($pdf)
        $from, $to = $old.GetPage(0).Size, $pdf.GetPage(0).Size
        if ($from.Width -eq $to.Height -and $from.Height -eq $to.Width) { 'ok' } else { 'WRONG SIZE' }
    }
    $row.Order     = Test-File 'order' $name $without $order
    $row.Rewrite   = Test-File 'rewrite' $name $count {
        param($pdf) Compare-Pictures $first (Get-Picture $pdf 0) $isFirstStable
    }
    $row.RewriteHighlight = Test-File 'rewrite-highlight' $name $count $highlight
    $row.RewriteOrder     = Test-File 'rewrite-order' $name $without $order
    [pscustomobject]$row
}
