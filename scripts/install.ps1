# atrain one-line installer (Windows PowerShell 5.1+ / PowerShell 7):
#
#   irm https://raw.githubusercontent.com/liyu1981/atrain/HEAD/scripts/install.ps1 | iex
#
# Downloads the latest GitHub release binary (override the version with
# $env:ATRAIN_VERSION = 'vX.Y.Z', the install dir with $env:ATRAIN_BIN_DIR).
$ErrorActionPreference = 'Stop'

$Repo = 'liyu1981/atrain'
$BinDir = if ($env:ATRAIN_BIN_DIR) { $env:ATRAIN_BIN_DIR } else { Join-Path $env:LOCALAPPDATA 'atrain\bin' }
$Version = $env:ATRAIN_VERSION

$arch = if ($env:PROCESSOR_ARCHITECTURE -eq 'ARM64') { 'aarch64' } else { 'x86_64' }
if ($arch -ne 'x86_64') {
    throw "atrain: unsupported architecture $arch; see https://github.com/$Repo/releases"
}
$triple = "$arch-pc-windows-msvc"

if (-not $Version) {
    $Version = (Invoke-RestMethod "https://api.github.com/repos/$Repo/releases/latest").tag_name
}
$Version = $Version.TrimStart('v')

$pkg = "atrain-$Version-$triple"
$url = "https://github.com/$Repo/releases/download/v$Version/$pkg.tar.gz"

$tmp = Join-Path ([System.IO.Path]::GetTempPath()) ("atrain-" + [guid]::NewGuid().ToString())
New-Item -ItemType Directory -Path $tmp | Out-Null
try {
    Write-Host "atrain: downloading $url"
    Invoke-WebRequest -Uri $url -OutFile "$tmp\$pkg.tar.gz" -UseBasicParsing
    Invoke-WebRequest -Uri "$url.sha256" -OutFile "$tmp\$pkg.tar.gz.sha256" -UseBasicParsing

    $expected = (Get-Content "$tmp\$pkg.tar.gz.sha256" -First 1).Split(' ')[0]
    $actual = (Get-FileHash "$tmp\$pkg.tar.gz" -Algorithm SHA256).Hash.ToLower()
    if ($expected -ne $actual) { throw "atrain: checksum mismatch (expected $expected, got $actual)" }

    tar -xzf "$tmp\$pkg.tar.gz" -C $tmp --strip-components 1
    New-Item -ItemType Directory -Path $BinDir -Force | Out-Null
    Copy-Item "$tmp\atrain.exe" "$BinDir\atrain.exe" -Force
    Write-Host "atrain: installed $BinDir\atrain.exe"

    $userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
    if ($userPath -notlike "*$BinDir*") {
        [Environment]::SetEnvironmentVariable('Path', "$userPath;$BinDir", 'User')
        Write-Host "atrain: added $BinDir to your user PATH (restart the shell)"
    }
} finally {
    Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
}