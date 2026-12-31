# The encryption of PDF files with the hashes and ciphers of .NET and Windows, for the scripts in
# this folder. Nothing here comes from Blatt or hayro, so that a mistake there cannot hide behind
# the same mistake here. Load it with a dot: . tools\pdf-encryption.ps1

# This file is plain ASCII, because Windows PowerShell reads others by the settings of the system.

# .NET has no RC4, but Windows does.
Add-Type -TypeDefinition @'
using System;
using System.ComponentModel;
using System.Runtime.InteropServices;

public static class Rc4 {
    [DllImport("bcrypt.dll", CharSet = CharSet.Unicode)]
    static extern int BCryptOpenAlgorithmProvider(
        out IntPtr algorithm, string name, string implementation, int flags);
    [DllImport("bcrypt.dll")]
    static extern int BCryptGenerateSymmetricKey(
        IntPtr algorithm, out IntPtr key, IntPtr memory, int memoryLength,
        byte[] secret, int secretLength, int flags);
    [DllImport("bcrypt.dll")]
    static extern int BCryptEncrypt(
        IntPtr key, byte[] input, int inputLength, IntPtr padding, byte[] vector, int vectorLength,
        byte[] output, int outputLength, out int written, int flags);
    [DllImport("bcrypt.dll")]
    static extern int BCryptDestroyKey(IntPtr key);
    [DllImport("bcrypt.dll")]
    static extern int BCryptCloseAlgorithmProvider(IntPtr algorithm, int flags);

    static void Check(int status) {
        if (status != 0) throw new Win32Exception("RC4 of Windows: 0x" + status.ToString("X8"));
    }

    /// Encrypts data or decrypts it, which is the same.
    public static byte[] Apply(byte[] secret, byte[] data) {
        if (data.Length == 0) return new byte[0];
        IntPtr algorithm, key;
        int written;
        var result = new byte[data.Length];
        Check(BCryptOpenAlgorithmProvider(out algorithm, "RC4", null, 0));
        Check(BCryptGenerateSymmetricKey(
            algorithm, out key, IntPtr.Zero, 0, secret, secret.Length, 0));
        Check(BCryptEncrypt(
            key, data, data.Length, IntPtr.Zero, null, 0, result, result.Length, out written, 0));
        BCryptDestroyKey(key);
        BCryptCloseAlgorithmProvider(algorithm, 0);
        return result;
    }
}
'@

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
    # PowerShell turns some empty arrays into nothing at all.
    foreach ($part in $args) {
        if ($null -ne $part) { $all.Write([byte[]]$part, 0, ([byte[]]$part).Length) }
    }
    , $all.ToArray()
}

function Get-Start([byte[]]$bytes, [int]$count) {
    $start = New-Object byte[] $count
    [Array]::Copy($bytes, $start, $count)
    , $start
}

function Get-Hex([byte[]]$bytes) { [BitConverter]::ToString($bytes).Replace('-', '') }

function Invoke-Rc4([byte[]]$key, [byte[]]$data) { , ([Rc4]::Apply($key, $data)) }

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
    , $latin.GetBytes($password.Replace([string][char]0x20AC, [string][char]0xA0))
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
