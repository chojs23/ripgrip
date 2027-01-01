# Makes target\packages\ripgrip-windows-x64.zip, for those who cannot or do not want to install it:
#
#   cargo build --locked --release
#   packaging\windows\zip.ps1
$ErrorActionPreference = 'Stop'
Set-Location "$PSScriptRoot\..\.."

$folder = 'target\zip'
Remove-Item $folder -Recurse -ErrorAction Ignore
New-Item "$folder\licenses", target\packages -ItemType Directory -Force | Out-Null
Copy-Item target\release\ripgrip.exe $folder
Copy-Item LICENSE, THIRD_PARTY.md, packaging\licenses.html, packaging\DuckDB-LICENSE.txt, crates\ripgrip-app\assets\*\*-LICENSE.txt "$folder\licenses"
Compress-Archive "$folder\*" target\packages\ripgrip-windows-x64.zip -Force
