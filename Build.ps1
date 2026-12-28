# Optional contributor packaging script. The application builds with cargo alone.
param([switch] $SignRelease)
$ErrorActionPreference = 'Stop'
Push-Location $PSScriptRoot
try {
    $modules = @{
        AMDFamily17 = 'DAE74615761B78BDF064DFB3E136252DDCC6FC727D88F14738D0E5800D427A91'
        IntelMSR = '30A5A302283DE1E080DFEE99E686ECA91D7E53E911095CB91A320FB961F1CE12'
        LpcIO = 'B3896A1CAB0D808FCA31FE2EBCAE045D59DAC690DA87B17C858BB8DA357EB45E'
    }
    foreach ($name in $modules.Keys) {
        if ((Get-FileHash -LiteralPath "vendor\pawnio\$name.bin" -Algorithm SHA256).Hash -ne $modules[$name]) {
            throw "Unexpected PawnIO module $name"
        }
    }
    cargo build --locked --example mock
    if ($LASTEXITCODE -ne 0) {throw 'Could not build the Rust test fixture'}
    cargo test --locked --all-targets
    if ($LASTEXITCODE -ne 0) {throw 'Rust tests failed'}
    cargo test --locked --bin rflow -- --ignored --skip live_github_metadata
    if ($LASTEXITCODE -ne 0) {throw 'Pipe integration tests failed'}
    cargo build --release --locked
    if ($LASTEXITCODE -ne 0) { throw 'Rust build failed' }

    $metadata = cargo metadata --format-version 1 --locked | ConvertFrom-Json
    $version = ($metadata.packages | Where-Object name -eq 'rflow').version
    $dir = Join-Path $PSScriptRoot "dist\RFlow-v$version"
    New-Item -ItemType Directory -Path $dir -Force | Out-Null
    if ($SignRelease) {
        $signed = Join-Path $dir "RFlow.$([Guid]::NewGuid().ToString('N')).exe"
        & .\packaging\windows\Sign-Release.ps1 -Executable 'target\release\rflow.exe' -Version $version -OutputPath $signed -Embed
        $verification = Start-Process -FilePath $signed -ArgumentList '--verify-release' -PassThru -Wait -WindowStyle Hidden
        if ($verification.ExitCode -ne 0) { throw 'RFlow release signature verification failed.' }
        Move-Item -LiteralPath $signed -Destination "$dir\RFlow.exe" -Force
    } else {
        Copy-Item -LiteralPath 'target\release\rflow.exe' -Destination "$dir\RFlow.exe" -Force
    }
    Copy-Item -LiteralPath 'LICENSE','README.md' -Destination $dir -Force
    $licenses = foreach ($dep in $metadata.packages) {
        if ($dep.name -eq 'windows' -or $dep.name -like 'windows-*' -or $dep.name -in 'serde','serde_core','serde_json','memchr','itoa','zmij','miniz_oxide','adler2') {
            "$($dep.name) $($dep.version)"
            $license = if ($dep.name -eq 'miniz_oxide') { 'LICENSE-MIT.md' } else { 'LICENSE-MIT' }
            Get-Content -LiteralPath (Join-Path (Split-Path $dep.manifest_path) $license) -Raw
        }
    }
    $licenses += "PawnIO.Modules 0.2.12 (LGPL-2.1-or-later). Copyright namazso."
    $licenses += "Source, headers and replacement instructions: https://github.com/spp0770/RFlow/tree/v$version/vendor/pawnio"
    $licenses += Get-Content -LiteralPath 'vendor\pawnio\COPYING' -Raw
    $licenses | Set-Content -LiteralPath "$dir\THIRD-PARTY.txt" -Encoding UTF8
    $zip = Join-Path $PSScriptRoot "dist\RFlow-v$version-windows-x64.zip"
    $files = 'RFlow.exe','README.md','LICENSE','THIRD-PARTY.txt' |
        ForEach-Object { Join-Path $dir $_ }
    Compress-Archive -LiteralPath $files -DestinationPath $zip -Force
    Get-FileHash -LiteralPath $zip -Algorithm SHA256
}
finally { Pop-Location }
