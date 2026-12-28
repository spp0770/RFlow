#requires -Version 7.0
# Maintainer-only step, run after the Windows executable is final.
# Example: ./Sign-Release.ps1 -Executable ./RFlow.exe -Version 0.8.1 -OutputPath ./RFlow.sig
# Use -Embed -OutputPath ./signed/RFlow.exe to create a new executable with the signature appended.
# Run from a trusted checkout in elevated PowerShell as the maintainer who protected the key.
# Only Administrators and SYSTEM can read the DPAPI-protected key file. This keeps applications
# running under the maintainer's ordinary, unelevated account from using the signing key.
using namespace System.Security.Cryptography
using namespace System.IO

[CmdletBinding()]
param(
    [Parameter(Mandatory)][string] $Executable,
    [Parameter(Mandatory)][string] $Version,
    [Parameter(Mandatory)][string] $OutputPath,
    [switch] $Embed
)

$ErrorActionPreference = 'Stop'
if (-not $IsWindows) { throw 'Signing requires PowerShell 7 on Windows.' }
if ($Version -cnotmatch '\A(0|[1-9][0-9]{0,4})(\.(0|[1-9][0-9]{0,4})){2}\z') {
    throw 'Expected a three-part release version, for example 0.8.1.'
}
[byte[]] $versionBytes = foreach ($part in $Version.Split('.')) {
    $number = [uint16]::Parse($part, [cultureinfo]::InvariantCulture)
    [byte]($number -band 255)
    [byte]($number -shr 8)
}

$exe = (Get-Item -LiteralPath $Executable).FullName
$destination = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputPath)

# The PKCS#8 importer takes a ReadOnlySpan, unsupported by older PowerShell 7 binders.
Add-Type -TypeDefinition @'
using System;
using System.Security.Cryptography;

public static class RFlowReleaseKey {
    public static void Import(ECDsa signer, byte[] pkcs8, byte[] expected) {
        signer.ImportPkcs8PrivateKey(pkcs8, out int used);
        ECParameters key = signer.ExportParameters(false);
        if (used != pkcs8.Length || key.Curve.Oid.Value != "1.2.840.10045.3.1.7" ||
            expected.Length != 64 || !key.Q.X.AsSpan().SequenceEqual(expected.AsSpan(0, 32)) ||
            !key.Q.Y.AsSpan().SequenceEqual(expected.AsSpan(32, 32))) {
            throw new CryptographicException("Expected the P-256 key matching release.pub.");
        }
    }
}
'@

# Hold the same read lock through version validation, hashing and optional copying.
$stream = [File]::OpenRead($exe)
try {
    $info = [Diagnostics.FileVersionInfo]::GetVersionInfo($exe)
    $productVersion = $info.ProductVersion
    if ("$($info.FileMajorPart).$($info.FileMinorPart).$($info.FileBuildPart)" -cne $Version) {
        throw 'Numeric file version does not match the release.'
    }
    if ($productVersion -cne $Version) {
        throw "Expected ProductVersion '$Version', found '$productVersion'."
    }
    $hash = [IncrementalHash]::CreateHash([HashAlgorithmName]::SHA256)
    try {
        $hash.AppendData([Text.Encoding]::ASCII.GetBytes("RFlow Windows release v1`0"))
        $hash.AppendData($versionBytes)
        $buffer = [byte[]]::new(65536)
        while (($length = $stream.Read($buffer, 0, $buffer.Length)) -gt 0) {
            $hash.AppendData($buffer, 0, $length)
        }
        $digest = $hash.GetHashAndReset()
    }
    finally { $hash.Dispose() }

    $publicKey = [File]::ReadAllBytes((Join-Path $PSScriptRoot 'release.pub'))
    $keyFile = Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'RFlow\windows-signing\private.dpapi'
    $signer = [ECDsa]::Create()
    try {
        $pkcs8 = [ProtectedData]::Unprotect([File]::ReadAllBytes($keyFile), $null, [DataProtectionScope]::CurrentUser)
        try { [RFlowReleaseKey]::Import($signer, $pkcs8, $publicKey) }
        finally { [Array]::Clear($pkcs8, 0, $pkcs8.Length) }

        # ECDsa.SignHash(byte[]) returns IEEE P1363 fixed-width r || s.
        $signature = $signer.SignHash($digest)
        if ($signature.Length -ne 64) { throw 'Unexpected P-256 signature length.' }
    }
    finally { $signer.Dispose() }

    $output = [File]::Open($destination, [FileMode]::CreateNew, [FileAccess]::Write, [FileShare]::None)
    try {
        if ($Embed) {
            $stream.Position = 0
            $stream.CopyTo($output)
        }
        $output.Write($versionBytes, 0, 6)
        $output.Write($signature, 0, 64)
    }
    finally { $output.Dispose() }
}
finally { $stream.Dispose() }
