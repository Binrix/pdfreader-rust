# Opens files that Blatt has saved with the PDF reader of Windows, and tells how their first page
# has been turned compared with the original.
#
# This is the second opinion on what the application itself writes to the disk. Nothing is
# installed for it and nothing leaves the computer.
#
# Usage, for one file or for two folders with files of the same names:
#   tools\check-saved-with-windows.ps1 -Saved C:\temp\saved.pdf -Original C:\temp\original.pdf
#   tools\check-saved-with-windows.ps1 -Saved C:\temp\saved -Original corpus
#
# With -Moved, the first page has been deleted and the second one moved to the end. Then this tells
# whether the first, the middle and the last page are the right ones.

param(
    [Parameter(Mandatory)][string]$Saved,
    [Parameter(Mandatory)][string]$Original,
    [int]$Processes = 8,
    [switch]$Moved,
    # Only for the processes that this script starts itself.
    [int]$Part = -1
)

$ErrorActionPreference = 'Stop'
$Saved    = (Resolve-Path -LiteralPath $Saved).ProviderPath
$Original = (Resolve-Path -LiteralPath $Original).ProviderPath
$isFolder = Test-Path -LiteralPath $Saved -PathType Container

if ($isFolder -and $Part -lt 0) {
    $jobs = 0..($Processes - 1) | ForEach-Object {
        Start-Job -ArgumentList $PSCommandPath, $Saved, $Original, $Processes, $Moved, $_ -ScriptBlock {
            & $args[0] -Saved $args[1] -Original $args[2] -Processes $args[3] -Moved:$args[4] -Part $args[5]
        }
    }
    $rows = @($jobs | Receive-Job -Wait -AutoRemoveJob | Sort-Object File)
    '| File | Pages | First page | Last page |'
    '|---|---:|---|---|'
    foreach ($row in $rows) { "| $($row.File) | $($row.Pages) | $($row.First) | $($row.Last) |" }
    ''
    $rows | Group-Object First | Sort-Object Count -Descending | ForEach-Object { "First page: $($_.Count) $($_.Name)" }
    if ($Moved) { $rows | Group-Object Middle | Sort-Object Count -Descending | ForEach-Object { "Middle page: $($_.Count) $($_.Name)" } }
    $rows | Group-Object Last | Sort-Object Count -Descending | ForEach-Object { "Last page: $($_.Count) $($_.Name)" }
    return
}

Add-Type -AssemblyName System.Runtime.WindowsRuntime, System.Drawing
[void][Windows.Data.Pdf.PdfDocument, Windows.Data.Pdf, ContentType = WindowsRuntime]
[void][Windows.Storage.StorageFile, Windows.Storage, ContentType = WindowsRuntime]
[void][Windows.Storage.Streams.InMemoryRandomAccessStream, Windows.Storage.Streams, ContentType = WindowsRuntime]

# Compares pictures. PowerShell itself would take seconds for each.
Add-Type -TypeDefinition @'
public static class Turned {
    const int Blocks = 48;

    /// Returns the average brightness of squares all over a picture. Single pixels would say
    /// little, because letters are never exactly the same after a turn.
    static double[,] Average(byte[] pixels, int width, int height) {
        var sums = new double[Blocks, Blocks];
        var counts = new double[Blocks, Blocks];
        for (int y = 0; y < height; y++) for (int x = 0; x < width; x++) {
            int i = (y * width + x) * 4, row = y * Blocks / height, column = x * Blocks / width;
            sums[row, column] += pixels[i] + pixels[i + 1] + pixels[i + 2];
            counts[row, column] += 3;
        }
        for (int r = 0; r < Blocks; r++) for (int c = 0; c < Blocks; c++) sums[r, c] /= System.Math.Max(1, counts[r, c]);
        return sums;
    }

    /// Returns how much a picture differs from another one after that has been turned clockwise
    /// by 0, 90, 180 and 270 degrees.
    public static double[] Differences(byte[] before, int width, int height, byte[] after, int newWidth, int newHeight) {
        double[,] a = Average(before, width, height), b = Average(after, newWidth, newHeight);
        var out4 = new double[4];
        int last = Blocks - 1;
        for (int r = 0; r < Blocks; r++) for (int c = 0; c < Blocks; c++) {
            out4[0] += System.Math.Abs(b[r, c] - a[r, c]);
            out4[1] += System.Math.Abs(b[r, c] - a[last - c, r]);
            out4[2] += System.Math.Abs(b[r, c] - a[last - r, last - c]);
            out4[3] += System.Math.Abs(b[r, c] - a[c, last - r]);
        }
        for (int i = 0; i < 4; i++) out4[i] /= Blocks * Blocks;
        return out4;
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
    $pdf = $waitForResult.MakeGenericMethod([Windows.Data.Pdf.PdfDocument]).Invoke(
        $null, @([Windows.Data.Pdf.PdfDocument]::LoadFromFileAsync($file.Result)))
    Wait-Task $pdf
    $pdf.Result
}

# Draws a page with this many pixels per unit of its size.
function Get-Picture($pdf, [int]$number, [double]$scale) {
    $page    = $pdf.GetPage($number)
    $stream  = New-Object Windows.Storage.Streams.InMemoryRandomAccessStream
    $options = New-Object Windows.Data.Pdf.PdfPageRenderOptions
    $options.DestinationWidth = [Math]::Max(1, [Math]::Round($page.Size.Width * $scale))
    Wait-Task ($waitForEnd.Invoke($null, @($page.RenderToStreamAsync($stream, $options))))
    $bitmap = New-Object Drawing.Bitmap ([IO.WindowsRuntimeStreamExtensions]::AsStreamForRead($stream))
    $all    = New-Object Drawing.Rectangle 0, 0, $bitmap.Width, $bitmap.Height
    $bits   = $bitmap.LockBits($all, 'ReadOnly', 'Format32bppArgb')
    $bytes  = New-Object byte[] ($bits.Stride * $bitmap.Height)
    [Runtime.InteropServices.Marshal]::Copy($bits.Scan0, $bytes, 0, $bytes.Length)
    $bitmap.UnlockBits($bits)
    [pscustomobject]@{ Width = $bitmap.Width; Height = $bitmap.Height; Bytes = $bytes; Size = $page.Size }
}

# Tells how a page has been turned.
function Get-Turn($old, $new, [int]$number) {
    # Both have to be equally large, or fine print looks different.
    $scale = 600 / $old.GetPage($number).Size.Width
    $a, $b = (Get-Picture $old $number $scale), (Get-Picture $new $number $scale)
    $d = [Turned]::Differences($a.Bytes, $a.Width, $a.Height, $b.Bytes, $b.Width, $b.Height)
    $best = 0..3 | Sort-Object { $d[$_] } | Select-Object -First 1
    $others = 0..3 | Where-Object { $_ -ne $best } | ForEach-Object { $d[$_] } | Measure-Object -Minimum
    $isOnItsSide = [Math]::Abs($a.Size.Width - $b.Size.Height) -lt 1 -and [Math]::Abs($a.Size.Height - $b.Size.Width) -lt 1
    if (($best % 2 -eq 1) -and -not $isOnItsSide) { return 'WRONG SIZE' }
    # A page can look the same after a turn.
    if ($others.Minimum - $d[$best] -lt 0.2) {
        if ($isOnItsSide) { return 'on its side, but the direction cannot be seen' }
        return 'cannot be told'
    }
    if ($d[$best] -gt 0.5 * $others.Minimum) { return "$(90 * $best) degrees, BUT NOT THE SAME" }
    "$(90 * $best) degrees"
}

# Tells whether a page is the one that it should be, and not one of those beside that.
function Get-Origin($old, $new, [int]$number, [int]$expected) {
    $scale = 600 / $old.GetPage($expected).Size.Width
    $b = Get-Picture $new $number $scale
    $far = [double]::MaxValue
    foreach ($page in $expected, ($expected - 1), ($expected + 1)) {
        if ($page -lt 0 -or $page -ge $old.PageCount) { continue }
        $a = Get-Picture $old $page $scale
        $d = [Turned]::Differences($a.Bytes, $a.Width, $a.Height, $b.Bytes, $b.Width, $b.Height)[0]
        if ($page -eq $expected) {
            if ($a.Width -ne $b.Width -or $a.Height -ne $b.Height) { return 'WRONG SIZE' }
            $own = $d
        } else { $far = [Math]::Min($far, $d) }
    }
    if ($own -gt 0.5) { return 'ANOTHER ONE' }
    if ($far - $own -lt 0.2) { return 'right, but so would be the one beside it' }
    'right'
}

function Test-File([string]$savedFile, [string]$originalFile) {
    $row = [ordered]@{ File = [IO.Path]::GetFileName($savedFile); Pages = ''; First = ''; Middle = ''; Last = '' }
    try { $new = Open-Pdf $savedFile } catch { $new = $null }
    try { $old = Open-Pdf $originalFile } catch { $old = $null }
    if ($new) { $row.Pages = $new.PageCount }
    if (-not $new) {
        $row.First = if ($old) { 'DOES NOT OPEN' } else { 'neither opens' }
    } elseif (-not $old) {
        $row.First = 'only the saved one opens'
    } elseif ($new.PageCount -ne $old.PageCount - [int][bool]$Moved) {
        $row.First = "WRONG COUNT, $($old.PageCount) before"
    } elseif ($Moved) {
        $last = $new.PageCount - 1
        $middle = [Math]::Floor($last / 2)
        $row.First = Get-Origin $old $new 0 $(if ($last -eq 0) { 1 } else { 2 })
        $row.Middle = if ($last -gt 1) { Get-Origin $old $new $middle ($middle + 2) } else { 'none' }
        $row.Last = if ($last -gt 0) { Get-Origin $old $new $last 1 } else { 'the only one' }
    } else {
        $row.First = Get-Turn $old $new 0
        $row.Last = if ($old.PageCount -gt 1) { Get-Turn $old $new ($old.PageCount - 1) } else { 'the only one' }
    }
    [pscustomobject]$row
}

if (-not $isFolder) { return Test-File $Saved $Original }
$files = @(Get-ChildItem -LiteralPath $Saved -Filter *.pdf | Sort-Object Name)
for ($i = $Part; $i -lt $files.Count; $i += $Processes) {
    $before = Join-Path $Original $files[$i].Name
    if (Test-Path -LiteralPath $before) { Test-File $files[$i].FullName $before }
}
