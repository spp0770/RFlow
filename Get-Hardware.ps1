# Run from the extracted portable folder. No elevation or driver installation.
[CmdletBinding()]
param([string]$Destination = (Join-Path $PSScriptRoot 'hardware'))

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$compiler = Join-Path $env:WINDIR 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
$source = Join-Path $PSScriptRoot 'bridge\Adapter.cs'
$uri = 'https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/releases/download/v0.9.6/LibreHardwareMonitor.zip'
$hash = '086D9F1B5A99E643EDC2CFAAAC16051685B551E4C5AC0B32A57C58C0E529C001'
$work = Join-Path ([System.IO.Path]::GetTempPath()) ('RFlow-' + [guid]::NewGuid().ToString('N'))
$zip = Join-Path $work 'LibreHardwareMonitor.zip'
$unpacked = Join-Path $work 'unpacked'
New-Item -ItemType Directory -Path $work | Out-Null
try {
    Write-Host 'Downloading LibreHardwareMonitor 0.9.6 from the upstream GitHub release...'
    Invoke-WebRequest -UseBasicParsing -Uri $uri -OutFile $zip
    if ((Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash -ne $hash) {
        throw 'Unexpected LibreHardwareMonitor SHA-256. No files installed.'
    }
    Expand-Archive -LiteralPath $zip -DestinationPath $unpacked
    $lib = Join-Path $unpacked 'LibreHardwareMonitorLib.dll'
    $output = Join-Path $unpacked 'RFlow.Adapter.exe'
    & $compiler /nologo /target:exe /platform:x64 /optimize+ /warnaserror+ "/out:$output" "/r:$lib" $source
    if ($LASTEXITCODE -ne 0) {throw 'Could not compile RFlow.Adapter.exe'}
    New-Item -ItemType Directory -Path $Destination -Force | Out-Null
    Get-ChildItem -LiteralPath $unpacked -Filter '*.dll' -File |
        Where-Object { $_.Name -notmatch '^(Aga\.|OxyPlot|Microsoft\.Win32\.TaskScheduler)' } |
        Copy-Item -Destination $Destination -Force
    Copy-Item -LiteralPath $output -Destination $Destination -Force
    Write-Host "Adapter prepared in $Destination. No drivers or services were installed."
}
finally {
    if ((Split-Path -Parent $work) -eq [System.IO.Path]::GetTempPath().TrimEnd('\') -and
        (Split-Path -Leaf $work) -match '^RFlow-[a-f0-9]{32}$') {
        Remove-Item -LiteralPath $work -Recurse -Force
    }
}
