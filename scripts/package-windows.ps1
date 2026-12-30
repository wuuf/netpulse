# Baut dist\NetPulse-<Version>-<Arch>.exe (portabel) und .msi. Braucht WiX Toolset 3.14.
param(
    [string]$Target = "x86_64-pc-windows-msvc",
    [ValidateSet("x64", "arm64")][string]$Arch = "x64"
)
$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..")

function Invoke-Checked([string]$Command, [string[]]$Arguments) {
    & $Command @Arguments
    if ($LASTEXITCODE -ne 0) { throw "$Command ist mit Code $LASTEXITCODE fehlgeschlagen" }
}

$version = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"' | Select-Object -First 1).Matches.Groups[1].Value
Invoke-Checked cargo @("build", "--release", "--locked", "--bin", "netpulse", "--target", $Target)

New-Item -ItemType Directory -Force dist | Out-Null
$name = "NetPulse-$version-$Arch"
$exe = "target\$Target\release\netpulse.exe"
Copy-Item $exe "dist\$name.exe" -Force

$wix = Join-Path $env:WIX "bin"
Invoke-Checked "$wix\candle.exe" @("-nologo", "-arch", $Arch, "-dVersion=$version", "-dExe=$exe",
    "-out", "target\$name.wixobj", "assets\installer.wxs")
# ICE91 warnt bei jeder Installation, die nur für den aktuellen Benutzer gilt.
Invoke-Checked "$wix\light.exe" @("-nologo", "-sice:ICE91", "-spdb", "-out", "dist\$name.msi", "target\$name.wixobj")
