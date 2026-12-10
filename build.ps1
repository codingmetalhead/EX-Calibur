# Compila el exe y el instalador Inno Setup.
$ErrorActionPreference = "Stop"
Set-Location $PSScriptRoot

cargo build --release
if ($LASTEXITCODE -ne 0) { throw "cargo build fallo" }

$iscc = "$env:LOCALAPPDATA\Programs\Inno Setup 7\ISCC.exe"
if (-not (Test-Path $iscc)) { $iscc = "C:\Program Files (x86)\Inno Setup 6\ISCC.exe" }
if (-not (Test-Path $iscc)) { throw "No encuentro ISCC.exe (Inno Setup)" }

& $iscc "installer.iss"
if ($LASTEXITCODE -ne 0) { throw "ISCC fallo" }

Get-ChildItem dist\*.exe | Select-Object Name, Length
