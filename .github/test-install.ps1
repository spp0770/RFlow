$ErrorActionPreference = 'Stop'
$env:LOCALAPPDATA = Join-Path $env:RUNNER_TEMP 'Test profile\Local'
$env:APPDATA = Join-Path $env:RUNNER_TEMP 'Test profile\Roaming'
./docs/install.ps1
$link = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\RFlow.lnk'
$app = (New-Object -ComObject WScript.Shell).CreateShortcut($link).TargetPath
if (!(Test-Path -LiteralPath $app) -or !$app.StartsWith($env:LOCALAPPDATA)) {throw 'Bad shortcut'}
$created = (Get-Item -LiteralPath $app).LastWriteTimeUtc
./docs/install.ps1
if ((Get-Item -LiteralPath $app).LastWriteTimeUtc -ne $created) {throw 'Reinstalled existing app'}
[IO.File]::AppendAllText($app, 'tampered')
try { ./docs/install.ps1; throw 'Accepted modified copy' }
catch { if ($_.Exception.Message -notlike '*differs from this release*') { throw } }
