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
# With -Marks, for text that has been marked, recolored and deleted:
#   cargo run --release -p blatt-pdf --example corpus -- marks --out C:\temp\marked corpus
#   tools\check-with-windows.ps1 -Changed C:\temp\marked [-Corpus corpus] -Marks
#
# With -Notes, for a note that has been set, edited, moved and deleted:
#   cargo run --release -p blatt-pdf --example corpus -- notes --out C:\temp\noted corpus
#   tools\check-with-windows.ps1 -Changed C:\temp\noted [-Corpus corpus] -Notes
#
# With -Forms, for fields that have been filled in, changed and emptied:
#   cargo run --release -p blatt-pdf --example corpus -- forms --out C:\temp\filled corpus
#   tools\check-with-windows.ps1 -Changed C:\temp\filled [-Corpus corpus] -Forms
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
    [switch]$Marks,
    [switch]$Notes,
    [switch]$Forms,
    # Only for the processes that this script starts itself.
    [int]$Part = -1
)

$ErrorActionPreference = 'Stop'
$Changed = (Resolve-Path $Changed).Path
$Corpus  = (Resolve-Path $Corpus).Path

$checks = 'Highlight', 'Turn', 'Order', 'Rewrite', 'RewriteHighlight', 'RewriteOrder'
$tools  = 'highlight', 'underline', 'strikeout', 'squiggly'
$steps  = 'new', 'recolored', 'deleted'
if ($Marks) { $checks = foreach ($tool in $tools) { foreach ($step in $steps) { "$tool-$step" } } }
if ($Notes) { $checks = 'note-new', 'note-edited', 'note-deleted' }
if ($Forms) { $checks = 'form-new', 'form-changed', 'form-emptied' }

# Every file is opened seven times, so the work is shared among several processes.
if ($Part -lt 0) {
    $jobs = 0..($Processes - 1) | ForEach-Object {
        Start-Job -ArgumentList $PSCommandPath, $Changed, $Corpus, $Passwords, $Processes, $Marks, $Notes, $Forms, $_ -ScriptBlock {
            & $args[0] -Changed $args[1] -Corpus $args[2] -Passwords $args[3] -Processes $args[4] `
                -Marks:$args[5] -Notes:$args[6] -Forms:$args[7] -Part $args[8]
        }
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

    static readonly int[] Around = { 0, 1, 3, 2 };

    /// Returns whether a point is in one of the shapes, which have eight numbers each: x and y of
    /// the corners, top left, top right, bottom left and bottom right.
    static bool IsIn(double[] shapes, double x, double y) {
        for (int s = 0; s < shapes.Length; s += 8) if (IsIn(shapes, s, x, y)) return true;
        return false;
    }

    static bool IsIn(double[] shapes, int s, double x, double y) {
        bool left = false, right = false;
        for (int i = 0; i < 4; i++) {
            int a = s + 2 * Around[i], b = s + 2 * Around[(i + 1) % 4];
            double side = (shapes[b] - shapes[a]) * (y - shapes[a + 1])
                - (shapes[b + 1] - shapes[a + 1]) * (x - shapes[a]);
            left |= side < 0;
            right |= side > 0;
        }
        return left != right;
    }

    /// Returns which pixels have their center in one of the shapes.
    static bool[] Inside(double[] shapes, int width, int height) {
        var inside = new bool[width * height];
        for (int s = 0; s < shapes.Length; s += 8) {
            double x0 = width, y0 = height, x1 = 0, y1 = 0;
            for (int i = s; i < s + 8; i += 2) {
                x0 = System.Math.Min(x0, shapes[i]); x1 = System.Math.Max(x1, shapes[i]);
                y0 = System.Math.Min(y0, shapes[i + 1]); y1 = System.Math.Max(y1, shapes[i + 1]);
            }
            int right = System.Math.Min(width, (int)x1 + 1), bottom = System.Math.Min(height, (int)y1 + 1);
            for (int y = System.Math.Max(0, (int)y0); y < bottom; y++)
                for (int x = System.Math.Max(0, (int)x0); x < right; x++)
                    if (!inside[y * width + x]) inside[y * width + x] = IsIn(shapes, s, x + 0.5, y + 0.5);
        }
        return inside;
    }

    /// Does the same as `Highlight` for shapes of any kind in pixels. The color is blue, green and
    /// red, and covers what is below it unless that `shines` through.
    public static int[] Marks(
        byte[] before, byte[] after, int width, int height, double[] shapes, int[] color, bool shines
    ) {
        const double Edge = 2;
        int outside = 0, inside = 0, visible = 0;
        bool[] all = Inside(shapes, width, height);
        for (int y = 0; y < height; y++) for (int x = 0; x < width; x++) {
            int i = (y * width + x) * 4;
            bool marked = all[y * width + x], wrong = false, differs = false;
            for (int c = 0; c < 3; c++) {
                double want = before[i + c];
                if (marked) want = shines ? want * color[c] / 255.0 : color[c];
                wrong |= System.Math.Abs(want - after[i + c]) > 5;
                differs |= marked && System.Math.Abs(want - before[i + c]) > 5;
            }
            if (differs) visible++;
            if (!wrong) continue;
            // No need to look at all of them once it is clear that the picture is another one.
            if (outside + inside > 1000) return new[] { outside, inside, visible };
            bool isEdge = false;
            for (double d = Edge / 8; d <= Edge && !isEdge; d += Edge / 8) for (int n = 0; n < 8; n++) {
                double dx = d * System.Math.Cos(n * System.Math.PI / 4);
                double dy = d * System.Math.Sin(n * System.Math.PI / 4);
                isEdge |= IsIn(shapes, x + 0.5 + dx, y + 0.5 + dy) != marked;
            }
            if (isEdge) continue;
            if (marked) inside++; else outside++;
        }
        return new[] { outside, inside, visible };
    }

    /// Returns how many pixels outside of an area have changed, and how many inside. The area is given
    /// as left, top, right and bottom side in pixels.
    public static int[] Within(byte[] before, byte[] after, int width, int height, double[] area) {
        const double Edge = 2;
        int outside = 0, inside = 0;
        for (int y = 0; y < height; y++) for (int x = 0; x < width; x++) {
            int i = (y * width + x) * 4;
            bool differs = false;
            for (int c = 0; c < 3; c++) differs |= System.Math.Abs(before[i + c] - after[i + c]) > 5;
            if (!differs) continue;
            bool isIn = x + Edge >= area[0] && y + Edge >= area[1]
                && x + 1 - Edge <= area[2] && y + 1 - Edge <= area[3];
            if (isIn) inside++; else outside++;
        }
        return new[] { outside, inside };
    }

    /// Returns how many pixels have changed that are in none of the areas, which have four numbers
    /// each: left, top, right and bottom side in pixels.
    public static int Beside(byte[] before, byte[] after, int width, int height, double[] areas) {
        const double Edge = 2;
        var inside = new bool[width * height];
        for (int a = 0; a < areas.Length; a += 4) {
            int right = System.Math.Min(width, (int)(areas[a + 2] + Edge) + 1);
            int bottom = System.Math.Min(height, (int)(areas[a + 3] + Edge) + 1);
            for (int y = System.Math.Max(0, (int)(areas[a + 1] - Edge)); y < bottom; y++)
                for (int x = System.Math.Max(0, (int)(areas[a] - Edge)); x < right; x++)
                    inside[y * width + x] = true;
        }
        int beside = 0;
        for (int i = 0; i < inside.Length; i++) {
            if (inside[i]) continue;
            for (int c = 0; c < 3; c++) if (System.Math.Abs(before[i * 4 + c] - after[i * 4 + c]) > 5) {
                beside++;
                break;
            }
        }
        return beside;
    }

    /// Returns the sides of what is different in an area of two pictures, or zeros if that is nothing.
    public static int[] Ink(byte[] a, byte[] b, int width, int height, double[] areas, int first) {
        const int Visible = 60;
        int x0 = width, y0 = height, x1 = 0, y1 = 0;
        int right = System.Math.Min(width, (int)System.Math.Ceiling(areas[first + 2]));
        int bottom = System.Math.Min(height, (int)System.Math.Ceiling(areas[first + 3]));
        for (int y = System.Math.Max(0, (int)areas[first + 1]); y < bottom; y++)
            for (int x = System.Math.Max(0, (int)areas[first]); x < right; x++) {
                int i = (y * width + x) * 4;
                bool differs = false;
                for (int c = 0; c < 3; c++) differs |= System.Math.Abs(a[i + c] - b[i + c]) > Visible;
                if (!differs) continue;
                x0 = System.Math.Min(x0, x); x1 = System.Math.Max(x1, x + 1);
                y0 = System.Math.Min(y0, y); y1 = System.Math.Max(y1, y + 1);
            }
        return x1 > x0 ? new[] { x0, y0, x1, y1 } : new[] { 0, 0, 0, 0 };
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

# Draws a page and returns its size and the bytes of all pixels. Lines need more of them.
function Get-Picture($pdf, [int]$number) {
    $page    = $pdf.GetPage($number)
    $stream  = New-Object Windows.Storage.Streams.InMemoryRandomAccessStream
    $options = New-Object Windows.Data.Pdf.PdfPageRenderOptions
    $options.DestinationWidth = if ($Marks -or $Notes -or $Forms) { 1200 } else { 400 }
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
    Get-Verdict $r $isStable
}

# Tells what is wrong, from how many pixels differ outside and inside of a marking, and how many can
# be seen of it.
function Get-Verdict([int[]]$r, [bool]$isStable) {
    if ($r[0] + $r[1] -gt 0) {
        if (-not $isStable) { return "$unstable ($($r[0] + $r[1]) pixels)" }
        return "DIFFERS ($($r[0]) outside, $($r[1]) inside)"
    }
    if ($r[2] -eq 0) { 'ok, invisible' } else { 'ok' }
}

# Checks the files that the example has written with markings for one document.
function Test-Marks([string]$name, [string]$path) {
    $list = Get-Content -LiteralPath (Join-Path $Changed "$name.txt")
    $page = [int]$list[0]
    $row = [ordered]@{ File = $name; Pages = '' }
    try { $old = Open-Pdf $path } catch {
        foreach ($check in $checks) { $row[$check] = Test-File $check $name 0 {} }
        return [pscustomobject]$row
    }
    $row.Pages = $old.PageCount
    $before    = Get-Picture $old $page
    $isStable  = [Pictures]::Same($before.Bytes, (Get-Picture $old $page).Bytes)
    # As blue, green and red.
    $colors = @{ new = 51, 230, 255; recolored = 140, 235, 140 }
    foreach ($tool in $tools) {
        $shapes = foreach ($line in $list -like "$tool *") {
            $numbers = @($line.Substring($tool.Length + 1).Split(' ') | ForEach-Object {
                [double]::Parse($_, [Globalization.CultureInfo]::InvariantCulture) })
            for ($n = 0; $n -lt 8; $n += 2) { $numbers[$n] * $before.Width; $numbers[$n + 1] * $before.Height }
        }
        foreach ($step in $steps) {
            $row["$tool-$step"] = Test-File "$tool-$step" $name $old.PageCount {
                param($pdf)
                $after = Get-Picture $pdf $page
                if ($before.Bytes.Length -ne $after.Bytes.Length) { return 'WRONG SIZE' }
                if ($step -eq 'deleted') { return Compare-Pictures $before $after $isStable }
                $r = [Pictures]::Marks($before.Bytes, $after.Bytes, $before.Width, $before.Height,
                    [double[]]$shapes, [int[]]$colors[$step], $tool -eq 'highlight')
                Get-Verdict $r $isStable
            }
        }
    }
    [pscustomobject]$row
}

# Checks the files that the example has written with a note for one document. Windows draws a sign of
# its own for every note, whatever picture that has, so this is about where it is.
function Test-Notes([string]$name, [string]$path) {
    $list = Get-Content -LiteralPath (Join-Path $Changed "$name.txt")
    $page = [int]$list[0]
    $row = [ordered]@{ File = $name; Pages = '' }
    try { $old = Open-Pdf $path } catch {
        foreach ($check in $checks) { $row[$check] = Test-File $check $name 0 {} }
        return [pscustomobject]$row
    }
    $row.Pages = $old.PageCount
    $before    = Get-Picture $old $page
    $isStable  = [Pictures]::Same($before.Bytes, (Get-Picture $old $page).Bytes)
    foreach ($check in $checks) {
        $step  = $check -replace 'note-'
        $sides = @("$($list -like "$step *")".Split(' ') | Select-Object -Skip 1 | ForEach-Object {
            [double]::Parse($_, [Globalization.CultureInfo]::InvariantCulture) })
        $row[$check] = Test-File $check $name $old.PageCount {
            param($pdf)
            $after = Get-Picture $pdf $page
            if ($before.Bytes.Length -ne $after.Bytes.Length) { return 'WRONG SIZE' }
            if ($step -eq 'deleted') { return Compare-Pictures $before $after $isStable }
            $area = @(0..3 | ForEach-Object { $sides[$_] * ($before.Width, $before.Height)[$_ % 2] })
            $r    = [Pictures]::Within($before.Bytes, $after.Bytes, $before.Width, $before.Height, [double[]]$area)
            # The sign of Windows is a circle, which fills three quarters of its area.
            $size = ($area[2] - $area[0]) * ($area[3] - $area[1])
            if ($r[0] -gt 0) {
                if ($isStable) { "DIFFERS ($($r[0]) outside)" } else { "$unstable ($($r[0]) pixels)" }
            } elseif ($r[1] -lt $size / 2) { "MISSING ($($r[1]) of $([int]$size) pixels)" } else { 'ok' }
        }
    }
    [pscustomobject]$row
}

# Checks the files that the example has written with a form for one document. What is in the fields has
# to be in the same places as when Blatt draws them, and nothing beside them may be different.
function Test-Forms([string]$name, [string]$path) {
    # In points. Windows takes other fonts, whose letters begin and end a little differently.
    $near = 2.6
    $row = [ordered]@{ File = $name; Pages = '' }
    try { $old = Open-Pdf $path } catch {
        foreach ($check in $checks) { $row[$check] = Test-File $check $name 0 {} }
        return [pscustomobject]$row
    }
    $row.Pages = $old.PageCount
    $list = foreach ($line in Get-Content -LiteralPath (Join-Path $Changed "$name.txt")) {
        $step, $page, $numbers = $line.Split(' ')
        $numbers = [double[]]($numbers | ForEach-Object {
            [double]::Parse($_, [Globalization.CultureInfo]::InvariantCulture) })
        [pscustomobject]@{ Step = $step; Page = [int]$page; Sides = $numbers }
    }
    if (-not $list) {
        foreach ($check in $checks) { $row[$check] = '-' }
        return [pscustomobject]$row
    }
    $empty = Open-Pdf (Join-Path $Changed "form-emptied-$name")
    foreach ($check in $checks) {
        $step = $check -replace 'form-'
        $row[$check] = Test-File $check $name $old.PageCount {
            param($pdf)
            $beside, $moved, $count = 0, 0, 0
            $worst = 0.0
            foreach ($page in ($list.Page | Sort-Object -Unique)) {
                $before, $after, $bare = (Get-Picture $old $page), (Get-Picture $pdf $page), (Get-Picture $empty $page)
                if ($before.Bytes.Length -ne $after.Bytes.Length) { return 'WRONG SIZE' }
                $width, $height = $before.Width, $before.Height
                $points = $old.GetPage($page).Size.Width * 72 / 96 / $width
                $fields = @($list | Where-Object { $_.Page -eq $page -and $_.Step -eq $step })
                $areas = [double[]]($fields | ForEach-Object {
                    $sides = $_.Sides; 0..3 | ForEach-Object { $sides[$_] * ($width, $height)[$_ % 2] } })
                $beside += [Pictures]::Beside($before.Bytes, $after.Bytes, $width, $height, $areas)
                for ($n = 0; $n -lt $fields.Count; $n++) {
                    $ink  = [Pictures]::Ink($bare.Bytes, $after.Bytes, $width, $height, $areas, 4 * $n)
                    $want = @(4..7 | ForEach-Object { $fields[$n].Sides[$_] * ($width, $height)[$_ % 2] })
                    $far  = (0..3 | ForEach-Object { [Math]::Abs($ink[$_] - $want[$_]) } | Measure-Object -Maximum).Maximum * $points
                    $count++
                    if ($far -gt $near) { $moved++ }
                    $worst = [Math]::Max($worst, $far)
                }
            }
            if ($beside -gt 0) { return "DIFFERS ($beside pixels beside the fields)" }
            if ($moved -gt 0) { return "ELSEWHERE ($moved of $count fields, up to $([int]$worst) points)" }
            "ok ($count fields, up to $($worst.ToString('0.0', [Globalization.CultureInfo]::InvariantCulture)) points)"
        }
    }
    [pscustomobject]$row
}

$files = @(Get-ChildItem -LiteralPath $Corpus -Filter *.pdf | Sort-Object Name)
for ($i = $Part; $i -lt $files.Count; $i += $Processes) {
    $name = $files[$i].Name
    if ($Marks -or $Notes -or $Forms) {
        if (Test-Path -LiteralPath (Join-Path $Changed "$name.txt")) {
            if ($Marks) { Test-Marks $name $files[$i].FullName }
            if ($Notes) { Test-Notes $name $files[$i].FullName }
            if ($Forms) { Test-Forms $name $files[$i].FullName }
        }
        continue
    }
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
