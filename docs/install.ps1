# RFlow per-user installer for Windows x64. No UAC, driver or startup changes.
# Source and downloads: https://github.com/spp0770/RFlow
& {
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue'
    $version = 'v0.8.0'
    $archiveHash = '402956CB3F934C8FC10C1F927F47F2A50F4777876B899F1B6C9ED70A007A3889'
    $appHash = 'CC2EBB5B1D6B7811915730D3AAE256CECD43F8C0EB667AF0E311A4F8AAC9F32D'
    $url = "https://github.com/spp0770/RFlow/releases/download/$version/RFlow-$version-windows-x64.zip"

    if ([Environment]::OSVersion.Platform -ne 'Win32NT' -or
        ($env:PROCESSOR_ARCHITECTURE -ne 'AMD64' -and $env:PROCESSOR_ARCHITEW6432 -ne 'AMD64')) {
        throw 'RFlow needs Windows x64. For Linux, use install.sh.'
    }
    $base = Join-Path $env:LOCALAPPDATA 'Programs\RFlow'
    $folder = Join-Path $base $version
    $app = Join-Path $folder 'RFlow.exe'
    $menu = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs'
    $link = Join-Path $menu 'RFlow.lnk'
    $shortcut = (New-Object -ComObject WScript.Shell).CreateShortcut($link)
    if ((Test-Path -LiteralPath $link) -and
        !$shortcut.TargetPath.StartsWith("$base\", [StringComparison]::OrdinalIgnoreCase)) {
        throw "An unrelated Start menu shortcut exists at $link. No changes made."
    }

    if (!(Test-Path -LiteralPath $folder)) {
        Write-Host "Downloading RFlow $version for Windows x64..."
        [void][IO.Directory]::CreateDirectory($base)
        $work = Join-Path $base ([Guid]::NewGuid().ToString('N'))
        $zip = Join-Path $work 'RFlow.zip'
        $stage = Join-Path $work 'app'
        [void][IO.Directory]::CreateDirectory($work)
        $protocol = [Net.ServicePointManager]::SecurityProtocol
        try {
            [Net.ServicePointManager]::SecurityProtocol = $protocol -bor [Net.SecurityProtocolType]::Tls12
            Invoke-WebRequest -UseBasicParsing -Uri $url -OutFile $zip -TimeoutSec 90
            if ((Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash -ne $archiveHash) {
                throw 'RFlow download failed SHA-256 verification. Nothing was installed.'
            }
            Add-Type -AssemblyName System.IO.Compression.FileSystem
            [IO.Compression.ZipFile]::ExtractToDirectory($zip, $stage)
            if ((Get-FileHash -LiteralPath (Join-Path $stage 'RFlow.exe') -Algorithm SHA256).Hash -ne $appHash) {
                throw 'Unexpected RFlow executable. Nothing was installed.'
            }
            [IO.Directory]::Move($stage, $folder)
        } finally {
            [Net.ServicePointManager]::SecurityProtocol = $protocol
            # Clean only our own download and the known files in our fresh staging folder.
            if ([IO.Directory]::Exists($stage)) {
                foreach ($file in 'RFlow.exe','README.md','LICENSE','THIRD-PARTY.txt') {
                    [IO.File]::Delete((Join-Path $stage $file))
                }
                [IO.Directory]::Delete($stage)
            }
            [IO.File]::Delete($zip)
            [IO.Directory]::Delete($work)
        }
    }

    if ((Get-FileHash -LiteralPath $app -Algorithm SHA256).Hash -ne $appHash) {
        throw "Existing copy at $folder differs from this release. It was left alone."
    }
    [void][IO.Directory]::CreateDirectory($menu)
    $shortcut.TargetPath = $app
    $shortcut.Arguments = ''
    $shortcut.WorkingDirectory = $folder
    $shortcut.IconLocation = "$app,0"
    $shortcut.Description = 'RFlow fan and temperature dashboard'
    $shortcut.Save()
    Write-Host "RFlow $version is installed. Open RFlow from the Start menu."
    Write-Host 'If RFlow is already running at sign-in, open its tray icon instead.'
}
