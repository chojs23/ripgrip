# Installs the app, starts it and removes it again, and then does the same with the one in the archive. It is meant
# for the computers of GitHub: on your own one, it would replace the app that you use.
$ErrorActionPreference = 'Stop'
Set-Location "$PSScriptRoot\..\..\target\packages"

function Test-App($program) {
    # Without the pipe, PowerShell does not wait for a program with a window.
    $version = & $program --version | Out-String
    if ($version -notmatch '^ripgrip \d') { throw "$program says: $version" }
    $app = Start-Process $program -PassThru
    foreach ($second in 1..30) {
        Start-Sleep 1
        $app.Refresh()
        if ($app.HasExited) { throw "$program has ended with $($app.ExitCode)" }
        if ($app.MainWindowHandle -ne 0) { break }
    }
    if ($app.MainWindowHandle -eq 0) { throw "$program shows no window" }
    "$program`: $($version.Trim()), with the window '$($app.MainWindowTitle)' after $second seconds"
    Stop-Process $app
    $app.WaitForExit()
}

$quiet = '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART'
$setup = Start-Process .\ripgrip-windows-x64-setup.exe $quiet -Wait -PassThru
if ($setup.ExitCode) { throw "The installer has ended with $($setup.ExitCode)" }
$folder = "$env:LOCALAPPDATA\Programs\ripgrip"
Test-App "$folder\ripgrip.exe"
$link = "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\ripgrip.lnk"
if (-not (Test-Path $link)) { throw 'The app is not in the start menu' }
Start-Process "$folder\unins000.exe" $quiet -Wait
if (Test-Path "$folder\ripgrip.exe") { throw 'The app is still there' }

$folder = Join-Path ([IO.Path]::GetTempPath()) ripgrip-zip
Expand-Archive ripgrip-windows-x64.zip $folder -Force
Test-App "$folder\ripgrip.exe"
