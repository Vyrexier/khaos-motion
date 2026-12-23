# Build a Windows release (Vault: 73 - Setup & Updates).
# Makes dist\khaos-motion-<version>-windows-x64.zip (the app, FFmpeg, licenses) and
# dist\khaos-motion-setup.exe (the installer people download first).
# Publish both on a GitHub Release tagged v<version>; its text is the change log the setup shows.
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
Set-Location $root

cargo build --release -p km_app
if ($LASTEXITCODE -ne 0) { throw 'build failed' }
# A fresh Windows has no Visual C++ runtime. The setup is a single file, so it (and the AI relay)
# carry the runtime inside; ONNX Runtime can't, so the app gets Microsoft's files beside it.
$env:RUSTFLAGS = '-C target-feature=+crt-static'
cargo build --release -p km_setup -p km_mcp --target-dir target\static
Remove-Item Env:RUSTFLAGS
if ($LASTEXITCODE -ne 0) { throw 'build failed' }
$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
$crt = & $vswhere -latest -products * -find 'VC\Redist\MSVC\*\x64\Microsoft.VC*.CRT\*.dll' | Where-Object { (Split-Path $_ -Leaf) -in 'msvcp140.dll', 'msvcp140_1.dll', 'vcruntime140.dll', 'vcruntime140_1.dll' }
if (@($crt).Count -ne 4) { throw "Visual C++ runtime files: expected 4, found $(@($crt).Count)" }

$version = (Select-String -Path "$root\Cargo.toml" -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
$dist = Join-Path $root 'dist'
$stage = Join-Path $dist 'stage'
if (Test-Path $dist) { Remove-Item -Recurse -Force $dist }
New-Item -ItemType Directory -Force (Join-Path $stage 'ffmpeg') | Out-Null

Copy-Item 'target\release\khaos-motion.exe', 'target\static\release\khaos-motion-mcp.exe', 'target\static\release\khaos-motion-setup.exe' $stage
Copy-Item $crt $stage
# ONNX Runtime's DirectML (AI depth on any graphics card) sits next to the app
Copy-Item 'target\release\DirectML.dll' $stage
Copy-Item 'assets\khaos-k.ico' (Join-Path $stage 'khaos-motion.ico')
Copy-Item 'LICENSE', 'ADDITIONAL-TERMS.md', 'TRADEMARKS.md', 'README.md' $stage
if (-not (Test-Path 'third_party\ffmpeg\bin\ffmpeg.exe')) { throw 'FFmpeg missing: put the LGPL shared build in third_party\ffmpeg\bin' }
Copy-Item 'third_party\ffmpeg\bin\*' (Join-Path $stage 'ffmpeg')
Copy-Item 'third_party\ffmpeg\LICENSE.txt' (Join-Path $stage 'ffmpeg\LICENSE.txt')

$zip = Join-Path $dist "khaos-motion-$version-windows-x64.zip"
& (Join-Path $env:SystemRoot 'System32\tar.exe') -a -c -f $zip -C $stage .  # Windows' bsdtar writes zip (not Git's tar)
if ($LASTEXITCODE -ne 0) { throw 'zip failed' }
Copy-Item 'target\static\release\khaos-motion-setup.exe' (Join-Path $dist 'khaos-motion-setup.exe')
Remove-Item -Recurse -Force $stage

Write-Host "Release v$version"
Get-ChildItem $dist | ForEach-Object { Write-Host ("  {0}  {1:N1} MB" -f $_.Name, ($_.Length / 1MB)) }
