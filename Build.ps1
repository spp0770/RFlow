# Produce a self-contained local app directory plus the lightweight GitHub zip.
$ErrorActionPreference = 'Stop'
Push-Location $PSScriptRoot
try {
    cargo build --release --locked
    if ($LASTEXITCODE -ne 0) { throw 'Rust build failed' }
    $dir = Join-Path $PSScriptRoot 'dist\RFlow-v0.2.0'
    $hw = Join-Path $dir 'hardware'
    New-Item -ItemType Directory -Path "$dir\bridge" -Force | Out-Null
    Copy-Item -LiteralPath 'target\release\rflow.exe' -Destination "$dir\RFlow.exe" -Force
    Copy-Item -LiteralPath 'bridge\Adapter.cs' -Destination "$dir\bridge" -Force
    Copy-Item -LiteralPath 'LICENSE','Get-Hardware.ps1','README.md' -Destination $dir -Force
    $metadata = cargo metadata --format-version 1 --locked | ConvertFrom-Json
    $licenses = foreach ($dep in $metadata.packages) {
        if ($dep.name -in 'windows-sys','windows-link','serde','serde_core','serde_json','memchr','itoa','zmij') {
            "$($dep.name) $($dep.version)"
            Get-Content -LiteralPath (Join-Path (Split-Path $dep.manifest_path) 'LICENSE-MIT') -Raw
        }
    }
    $licenses | Set-Content -LiteralPath "$dir\THIRD-PARTY.txt" -Encoding UTF8
    & "$dir\Get-Hardware.ps1"
    $csc = Join-Path $env:WINDIR 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
    $fake = Join-Path $PSScriptRoot 'target\RFlow.Adapter.Tests.exe'
    & $csc /nologo /target:exe /platform:x64 /optimize+ /warnaserror+ /main:Tests "/out:$fake" "/r:$hw\LibreHardwareMonitorLib.dll" bridge\Adapter.cs bridge\Tests.cs
    if ($LASTEXITCODE -ne 0) {throw 'Could not compile adapter tests'}
    & $fake
    if ($LASTEXITCODE -ne 0) {throw 'Adapter tests failed'}
    cargo test --locked --all-targets
    if ($LASTEXITCODE -ne 0) {throw 'Rust tests failed'}
    cargo test --locked --bin rflow -- --ignored
    if ($LASTEXITCODE -ne 0) {throw 'Pipe integration test failed'}

    $zip = Join-Path $PSScriptRoot 'dist\RFlow-v0.2.0-windows-x64.zip'
    $files = 'RFlow.exe','bridge','Get-Hardware.ps1','README.md','LICENSE','THIRD-PARTY.txt' |
        ForEach-Object { Join-Path $dir $_ }
    Compress-Archive -LiteralPath $files -DestinationPath $zip -Force
    Get-FileHash -LiteralPath $zip -Algorithm SHA256
}
finally { Pop-Location }
