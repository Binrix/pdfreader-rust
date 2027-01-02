# Decrypts changed PDF files with .NET and compares them with the originals.
#
# Blatt encrypts what it writes, and hayro decrypts it. This is the second opinion: the hashes and
# ciphers are those of .NET and Windows, and the files are read by the few lines below. Everything
# in a changed file has to be in its original as well, but the highlight or the note. Nothing is
# installed for it and nothing leaves the computer.
#
# Usage:
#   cargo run --release -p blatt-pdf --example corpus -- check --out C:\temp\changed corpus
#   tools\check-encryption-with-dotnet.ps1 -Changed C:\temp\changed [-Corpus corpus]
#
# The same with `notes` in place of `check`, which writes files with a note, and with `forms`, which
# fills in those in crates\blatt-testkit\src\locked that have a form.
#
# Files that are not encrypted are left out, and so are those with ciphers of different kinds.

param(
    [Parameter(Mandatory)][string]$Changed,
    [string]$Corpus = (Join-Path (Split-Path -Parent $PSScriptRoot) 'corpus'),
    # For the corpus, and for the files in crates\blatt-testkit\src\locked. This file is plain
    # ASCII, because Windows PowerShell reads others by the settings of the system.
    [string[]]$Passwords = @('', 'view', "Schl$([char]0xFC)ssel")
)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'pdf-encryption.ps1')

Add-Type -ReferencedAssemblies System.Core -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.IO;
using System.IO.Compression;
using System.Linq;
using System.Security.Cryptography;
using System.Text;
using System.Text.RegularExpressions;

/// Reads the objects of a file from its start to its end, without the cross-references.
public class Pdf {
    public class Name { public string Text; }
    public class Reference { public int Number; }
    class Word { public string Text; }
    public class Item {
        public int Number, Generation;
        public object Value;
        public byte[] Data;
        public Dictionary<string, object> Dict { get { return Value as Dictionary<string, object>; } }
        public string Kind { get { return NameIn(Dict, "Type"); } }
    }

    /// RC4 of Windows, which comes from another script.
    public static Func<byte[], byte[], byte[]> Rc4;

    static readonly Encoding Latin = Encoding.GetEncoding(28591);
    readonly byte[] file;
    int at;
    public Dictionary<int, Item> Items = new Dictionary<int, Item>();
    public Dictionary<string, object> Trailer;

    public Pdf(byte[] file) {
        this.file = file;
        while (true) {
            SkipSpace();
            if (at >= file.Length) break;
            int start = at;
            object first = Read();
            if (first is double) {
                object second = Read(), word = Read();
                if (second is double && word is Word && ((Word)word).Text == "obj") {
                    ReadItem((int)(double)first, (int)(double)second);
                } else {
                    at = start;
                    Read();
                }
            } else if (first is Word && ((Word)first).Text == "trailer") {
                Take((Dictionary<string, object>)Read());
            }
        }
    }

    void Take(Dictionary<string, object> trailer) {
        if (trailer.ContainsKey("Encrypt")) Trailer = trailer;
    }

    void ReadItem(int number, int generation) {
        var item = new Item { Number = number, Generation = generation, Value = Read() };
        Items[number] = item;
        int end = at;
        SkipSpace();
        if (item.Dict == null || !Starts("stream")) { at = end; return; }
        at += 6;
        if (file[at] == 13) at++;
        if (file[at] == 10) at++;
        object length;
        item.Dict.TryGetValue("Length", out length);
        // It may be another object, which can come later.
        int count = length is double ? (int)(double)length : Find("endstream", at) - at;
        if (!(length is double)) {
            if (file[at + count - 1] == 10) count--;
            if (file[at + count - 1] == 13) count--;
        }
        item.Data = file.Skip(at).Take(count).ToArray();
        at += count;
        if (item.Kind == "XRef") Take(item.Dict);
    }

    int Find(string text, int from) {
        for (int i = from; i + text.Length <= file.Length; i++) if (Starts(text, i)) return i;
        return file.Length;
    }

    bool Starts(string text) { return Starts(text, at); }

    bool Starts(string text, int from) {
        if (from + text.Length > file.Length) return false;
        for (int i = 0; i < text.Length; i++) if (file[from + i] != text[i]) return false;
        return true;
    }

    static bool IsSpace(int b) { return b == 0 || b == 9 || b == 10 || b == 12 || b == 13 || b == 32; }
    static bool IsRegular(int b) { return !IsSpace(b) && "()<>[]{}/%".IndexOf((char)b) < 0; }

    void SkipSpace() {
        while (at < file.Length && (IsSpace(file[at]) || file[at] == '%')) {
            if (file[at] == '%') while (at < file.Length && file[at] != 10 && file[at] != 13) at++;
            else at++;
        }
    }

    string Regular() {
        int start = at;
        while (at < file.Length && IsRegular(file[at])) at++;
        return Latin.GetString(file, start, at - start);
    }

    object Read() {
        SkipSpace();
        if (at >= file.Length) return null;
        if (Starts("<<")) {
            at += 2;
            var dict = new Dictionary<string, object>();
            for (SkipSpace(); !Starts(">>"); SkipSpace()) {
                string key = ((Name)Read()).Text;
                dict[key] = Read();
            }
            at += 2;
            return dict;
        }
        switch ((char)file[at]) {
            case '[':
                at++;
                var list = new List<object>();
                for (SkipSpace(); file[at] != ']'; SkipSpace()) list.Add(Read());
                at++;
                return list;
            case '(': return ReadString();
            case '<':
                at++;
                var digits = new StringBuilder();
                for (; file[at] != '>'; at++) if (!IsSpace(file[at])) digits.Append((char)file[at]);
                at++;
                if (digits.Length % 2 == 1) digits.Append('0');
                return Enumerable.Range(0, digits.Length / 2)
                    .Select(i => Convert.ToByte(digits.ToString(2 * i, 2), 16)).ToArray();
            case '/':
                at++;
                var name = new StringBuilder(Regular());
                for (int i = 0; i + 2 < name.Length; i++) if (name[i] == '#') {
                    char c = (char)Convert.ToByte(name.ToString(i + 1, 2), 16);
                    name.Remove(i, 3).Insert(i, c);
                }
                return new Name { Text = name.ToString() };
        }
        string text = Regular();
        if (text == "") { at++; return null; }
        double number;
        var invariant = System.Globalization.CultureInfo.InvariantCulture;
        if (!double.TryParse(text, System.Globalization.NumberStyles.Float, invariant, out number)) {
            return new Word { Text = text };
        }
        // A reference is two numbers and a letter.
        int after = at;
        SkipSpace();
        if (Regular().All(char.IsDigit) && at > after) {
            SkipSpace();
            if (Starts("R") && (at + 1 >= file.Length || !IsRegular(file[at + 1]))) {
                at++;
                return new Reference { Number = (int)number };
            }
        }
        at = after;
        return number;
    }

    byte[] ReadString() {
        var bytes = new List<byte>();
        int depth = 1;
        for (at++; ; at++) {
            byte b = file[at];
            if (b == ')' && --depth == 0) { at++; return bytes.ToArray(); }
            if (b == '(') depth++;
            if (b == 13) { bytes.Add(10); if (file[at + 1] == 10) at++; continue; }
            if (b != '\\') { bytes.Add(b); continue; }
            b = file[++at];
            int escape = "nrtbf".IndexOf((char)b);
            if (escape >= 0) bytes.Add((byte)"\n\r\t\b\f"[escape]);
            else if (b == 13) { if (file[at + 1] == 10) at++; }
            else if (b >= '0' && b <= '7') {
                int value = b - '0';
                for (int i = 0; i < 2 && file[at + 1] >= '0' && file[at + 1] <= '7'; i++) {
                    value = value * 8 + file[++at] - '0';
                }
                bytes.Add((byte)value);
            } else if (b != 10) bytes.Add(b);
        }
    }

    public static string NameIn(Dictionary<string, object> dict, string key) {
        object value;
        if (dict == null || !dict.TryGetValue(key, out value) || !(value is Name)) return null;
        return ((Name)value).Text;
    }

    /// Whether everybody can read the metadata of the document, given the value of /Encrypt.
    public static bool HasOpenMetadata(Dictionary<string, object> encryption) {
        object value;
        encryption.TryGetValue("EncryptMetadata", out value);
        return value is Word && ((Word)value).Text == "false";
    }

    public object Follow(object value) {
        var reference = value as Reference;
        return reference == null ? value : Items[reference.Number].Value;
    }

    /// Everything that is encrypted, as anybody with the key can read it: the strings, and the
    /// hashes of the data of streams. `cipher` is RC4, AESV2 or AESV3.
    public List<string> Decrypt(byte[] key, string cipher) {
        var encryption = Trailer["Encrypt"] as Reference;
        var texts = new List<string>();
        bool isOpen = HasOpenMetadata((Dictionary<string, object>)Follow(Trailer["Encrypt"]));
        foreach (var item in Items.Values) {
            if (encryption != null && encryption.Number == item.Number) continue;
            if (item.Kind == "XRef") continue;
            var itemKey = KeyOf(key, cipher, item);
            Add(texts, item.Value, bytes => Decrypt(itemKey, cipher, bytes));
            if (item.Data == null) continue;
            // That is metadata which everybody can read, and it says so. The small pictures of pages
            // in there go as soon as a page goes.
            if (isOpen && item.Kind == "Metadata") {
                string pictures = @"<(\w+:Thumbnails)>.*?</\1>";
                texts.Add("open " + Regex.Replace(Latin.GetString(item.Data), pictures, ""));
                continue;
            }
            var data = Decrypt(itemKey, cipher, item.Data);
            if (item.Kind != "ObjStm") {
                texts.Add(Describe(data));
                continue;
            }
            // The strings in there are not encrypted once more.
            if (NameIn(item.Dict, "Filter") == "FlateDecode") data = Unpack(data);
            int first = (int)(double)item.Dict["First"], count = (int)(double)item.Dict["N"];
            var packed = new Pdf(new byte[0], data);
            var starts = new List<int>();
            for (int i = 0; i < count; i++) {
                packed.Read();
                starts.Add(first + (int)(double)packed.Read());
            }
            foreach (int start in starts) {
                packed.at = start;
                Add(texts, packed.Read(), bytes => bytes);
            }
        }
        return texts;
    }

    Pdf(byte[] nothing, byte[] packed) { file = packed; }

    static byte[] Unpack(byte[] data) {
        // Without the two bytes that zlib puts in front.
        using (var stream = new DeflateStream(new MemoryStream(data, 2, data.Length - 2), CompressionMode.Decompress)) {
            var all = new MemoryStream();
            stream.CopyTo(all);
            return all.ToArray();
        }
    }

    static string Describe(byte[] data) {
        string text = Latin.GetString(data);
        // In the colors of the example `corpus`; the originals can have others.
        if (text.StartsWith("/G gs 1 0.902 0.2 rg")) return "the highlight";
        string[] lines = { "0.302 0.271 0.059 rg", "0.18 0.278 0.165 rg" };
        if (lines.Any(line => text.StartsWith(line))) return "the note";
        // That is what programs look for in the picture of a field.
        if (text.Contains("/Tx BMC")) {
            var words = Regex.Matches(text, @"\((.*?)\) ?Tj").Cast<Match>();
            return "the field '" + string.Concat(words.Select(word => word.Groups[1].Value)) + "'";
        }
        using (var hash = SHA256.Create()) return "stream " + Convert.ToBase64String(hash.ComputeHash(data));
    }

    static void Add(List<string> texts, object value, Func<byte[], byte[]> decrypt) {
        var dict = value as Dictionary<string, object>;
        var list = value as List<object>;
        if (dict != null) foreach (var entry in dict.Values) Add(texts, entry, decrypt);
        if (list != null) foreach (var entry in list) Add(texts, entry, decrypt);
        if (value is byte[]) texts.Add("string " + Latin.GetString(decrypt((byte[])value)));
    }

    static byte[] KeyOf(byte[] key, string cipher, Item item) {
        if (cipher == "AESV3") return key;
        var all = new List<byte>(key);
        all.AddRange(BitConverter.GetBytes(item.Number).Take(3));
        all.AddRange(BitConverter.GetBytes(item.Generation).Take(2));
        if (cipher == "AESV2") all.AddRange(Latin.GetBytes("sAlT"));
        using (var hash = MD5.Create()) {
            return hash.ComputeHash(all.ToArray()).Take(Math.Min(key.Length + 5, 16)).ToArray();
        }
    }

    static byte[] Decrypt(byte[] key, string cipher, byte[] data) {
        if (cipher == "RC4") return Rc4(key, data);
        // Some programs leave out what is empty.
        if (data.Length == 0) return data;
        using (var aes = Aes.Create()) {
            aes.Mode = CipherMode.CBC;
            // This fails unless the last block is filled up as it has to be.
            aes.Padding = PaddingMode.PKCS7;
            aes.Key = key;
            aes.IV = data.Take(16).ToArray();
            using (var decryptor = aes.CreateDecryptor()) {
                return decryptor.TransformFinalBlock(data, 16, data.Length - 16);
            }
        }
    }
}
'@
[Pdf]::Rc4 = [Delegate]::CreateDelegate(
    [Pdf].GetField('Rc4').FieldType, [Rc4].GetMethod('Apply'))

# Finds the key of a file, to which one of the passwords leads. Algorithms 2, 2.A and 6 of
# ISO 32000-2, for the password of the user; $Passwords can also have one of the owner.
function Find-Key($pdf, $dict) {
    $revision = [int]$dict['R']
    $o, $u = $dict['O'], $dict['U']
    foreach ($password in $Passwords) {
        $bytes = Get-PasswordBytes $password $revision
        if ($revision -ge 5) {
            $u48 = Get-Start $u 48
            foreach ($way in @($u, 'UE', (New-Object byte[] 0)), @($o, 'OE', $u48)) {
                $check, $entry, $more = $way
                $hash = Get-Hash56 $bytes ([byte[]]$check[32..39]) $more $revision
                if ((Get-Hex $hash) -ne (Get-Hex (Get-Start $check 32))) { continue }
                $between = Get-Hash56 $bytes ([byte[]]$check[40..47]) $more $revision
                $aes = [Security.Cryptography.Aes]::Create()
                $aes.Padding = 'None'
                $aes.Key = $between
                $aes.IV = New-Object byte[] 16
                return , $aes.CreateDecryptor().TransformFinalBlock($dict[$entry], 0, 32)
            }
            continue
        }
        $open = if ([Pdf]::HasOpenMetadata($dict)) { [byte[]](255, 255, 255, 255) }
        $length = if ([int]$dict['V'] -eq 1) { 5 } else { [int]$dict['Length'] / 8 }
        $id = $pdf.Follow($pdf.Trailer['ID'])
        $id = if ($id) { $id[0] } else { New-Object byte[] 0 }
        # As the password of the owner, it decrypts the one of the user.
        $hash = $md5.ComputeHash((Get-Padded $bytes))
        if ($revision -ge 3) { foreach ($i in 1..50) { $hash = $md5.ComputeHash($hash) } }
        $ownerKey = Get-Start $hash $length
        $last = if ($revision -eq 2) { 0 } else { 19 }
        $behind = $o
        foreach ($round in $last..0) {
            [byte[]]$changed = $ownerKey | ForEach-Object { $_ -bxor $round }
            $behind = Invoke-Rc4 $changed $behind
        }
        foreach ($try in (Get-Padded $bytes), (Get-Padded $behind)) {
            $flags = [BitConverter]::GetBytes([int][long]$dict['P'])
            $hash = $md5.ComputeHash((Join-Bytes $try $o $flags $id $open))
            if ($revision -ge 3) {
                foreach ($i in 1..50) { $hash = $md5.ComputeHash((Get-Start $hash $length)) }
            }
            $key = Get-Start $hash $length
            $check = if ($revision -eq 2) {
                Invoke-Rounds $key $padding $revision
            } else {
                Invoke-Rounds $key $md5.ComputeHash((Join-Bytes $padding $id)) $revision
            }
            if ((Get-Hex $check) -ne (Get-Hex (Get-Start $u $check.Length))) { continue }
            # Shorter keys are filled up for crypt filters, which no standard says.
            if ([int]$dict['V'] -eq 4) { $key = Get-Start (Join-Bytes $key (New-Object byte[] 16)) 16 }
            return , $key
        }
    }
}

# Returns everything in a file that is encrypted, or nothing if none of it is.
function Read-Texts([string]$path) {
    $pdf = New-Object Pdf (, [IO.File]::ReadAllBytes($path))
    if (-not $pdf.Trailer) { return }
    $dict = $pdf.Follow($pdf.Trailer['Encrypt'])
    $strings, $streams = [Pdf]::NameIn($dict, 'StrF'), [Pdf]::NameIn($dict, 'StmF')
    if ($strings -ne $streams -or $streams -eq 'Identity') { return }
    $cipher = if ($streams) { [Pdf]::NameIn($dict['CF'][$streams], 'CFM') } else { 'RC4' }
    if ($cipher -eq 'V2') { $cipher = 'RC4' }
    $key = Find-Key $pdf $dict
    if (-not $key) { throw 'no password leads to its key' }
    , $pdf.Decrypt($key, $cipher)
}

# What the notes of the example say, as strings of a PDF file.
$letters = 0xFC, 0xDF, 0x6F22, 0x5B57, 0xD83D, 0xDE42 | ForEach-Object { [char]$_ }
$first   = "$([char]0xFEFF)Secret`rzweite Zeile: Gr$($letters[0])$($letters[1])e, $($letters[2])$($letters[3]) $($letters[4])$($letters[5])"
$notes   = @{
    'note-new'    = "string $($latin.GetString([Text.Encoding]::BigEndianUnicode.GetBytes($first)))"
    'note-edited' = 'string Something else'
}

# What the example writes into the form of these files. Anything else, such as the name of an option,
# has been there before.
$umlaut, $euro = [char]0xE4, [char]0x20AC
$fields = @{ 'form-new' = 'Zq0', 'Third'; 'form-changed' = 'Xw0', 'First' }

$bad = 0
foreach ($original in Get-ChildItem -LiteralPath $Corpus -Filter *.pdf | Sort-Object Name) {
    $kinds    = 'highlight', 'turn', 'order', 'rewrite', 'rewrite-highlight', 'rewrite-order', 'note-new', 'note-edited', 'note-deleted', 'form-new', 'form-changed', 'form-emptied'
    $versions = @($kinds |
        ForEach-Object { Join-Path $Changed "$_-$($original.Name)" } |
        Where-Object { Test-Path -LiteralPath $_ })
    # Quicker than to read them all.
    $text = $latin.GetString([IO.File]::ReadAllBytes($original.FullName))
    if (-not $versions -or -not $text.Contains('/Encrypt')) { continue }
    $before = Read-Texts $original.FullName
    if (-not $before) { "$($original.Name): left out"; continue }
    $known = New-Object 'Collections.Generic.HashSet[string]' (, [string[]]$before)
    foreach ($version in $versions) {
        $name = [IO.Path]::GetFileName($version)
        try {
            $after = Read-Texts $version
            # Blatt writes dates in its own way.
            $new = @($after | Where-Object { -not $known.Contains($_) -and $_ -notlike 'string D:*' })
            $wanted = if ($name -like '*highlight-*') { 'the highlight' } else { '' }
            foreach ($kind in $notes.Keys) {
                if ($name -like "$kind-*") { $wanted = "$($notes[$kind]), the note" }
            }
            foreach ($kind in $fields.Keys) {
                if ($name -notlike "$kind-*") { continue }
                $text, $option = $fields[$kind]
                $value  = $latin.GetString([Text.Encoding]::BigEndianUnicode.GetBytes("$([char]0xFEFF)$text $umlaut$euro"))
                $wanted = "string $value, the field '$option', the field '$text $umlaut$([char]0x80)'"
            }
            if ($name -like 'form-emptied-*') { $wanted = "the field '', the field ''" }
            $new = @($new | Sort-Object)
            $streams = @($after | Where-Object { $_ -like 'stream *' }).Count
            $isRight = $streams -and ($new -join ', ') -eq $wanted
            $result = if ($isRight) { 'ok' } else { $bad++; "WRONG: $($new.Count) are not in the original: $($new -join ', ')" }
            "${name}: $result ($streams streams, $($after.Count - $streams) others, new: $($new.Count))"
        } catch {
            $bad++
            "${name}: FAILS: $($_.Exception.Message)"
        }
    }
}
if ($bad) { throw "$bad files are wrong" }
'All of them are right'
