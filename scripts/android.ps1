# Build (and optionally install and start) the Android app (Vault: 75 - Mobile (Android)).
#   scripts\android.ps1                 build for the emulator (x86_64)
#   scripts\android.ps1 -Phone          build for a phone (arm64)
#   scripts\android.ps1 -Run            also install on the running emulator / connected phone and start it
#   scripts\android.ps1 -Phone -Release a fully optimised build (what to test speed with and to publish);
#                                       signed with the same debug key, so it installs over the other
# Needs the Android SDK + NDK in %USERPROFILE%\Android\Sdk, JDK 21, and `cargo install cargo-apk`.
param([switch]$Phone, [switch]$Run, [switch]$Release)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
Set-Location $root

if (-not $env:ANDROID_HOME) { $env:ANDROID_HOME = Join-Path $env:USERPROFILE 'Android\Sdk' }
$ndk = Get-ChildItem (Join-Path $env:ANDROID_HOME 'ndk') -Directory | Sort-Object Name -Descending | Select-Object -First 1
if (-not $ndk) { throw "No NDK in $env:ANDROID_HOME\ndk" }
$env:ANDROID_NDK_ROOT = $ndk.FullName
if (-not $env:JAVA_HOME -or -not (Test-Path (Join-Path $env:JAVA_HOME 'bin\java.exe'))) {
    $jdk = Get-ChildItem 'C:\Program Files\Java' -Directory -Filter 'jdk*' | Sort-Object Name -Descending | Select-Object -First 1
    if ($jdk) { $env:JAVA_HOME = $jdk.FullName }
}
# a debug build without debug info: the APK stays small enough to install quickly
$env:CARGO_PROFILE_DEV_DEBUG = 'false'

$target = if ($Phone) { 'aarch64-linux-android' } else { 'x86_64-linux-android' }
if ($Release) {
    # the same key as debug builds: a phone updates in place and keeps its projects
    $env:CARGO_APK_RELEASE_KEYSTORE = Join-Path $env:USERPROFILE '.android\debug.keystore'
    $env:CARGO_APK_RELEASE_KEYSTORE_PASSWORD = 'android'
    cargo apk build -p km_mobile --target $target --release
    $apk = Join-Path $root 'target\release\apk\khaos-motion.apk'
} else {
    cargo apk build -p km_mobile --target $target
    $apk = Join-Path $root 'target\debug\apk\khaos-motion.apk'
}
if (-not (Test-Path $apk)) { throw 'APK was not made' }
Write-Host ("APK: {0}  {1:N1} MB" -f $apk, ((Get-Item $apk).Length / 1MB))

if ($Run) {
    $adb = Join-Path $env:ANDROID_HOME 'platform-tools\adb.exe'
    & $adb install -r $apk
    & $adb shell am start -n 'com.khaosclip.khaosmotion/android.app.NativeActivity'
}
