# Builds the native test screen and copies it to dist\zrust-native-test.apk. The main app does not use this.
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$tools = Join-Path $root 'tools'

$env:TEMP = Join-Path $root '.tmp'
$env:TMP = $env:TEMP
New-Item -ItemType Directory -Force $env:TEMP | Out-Null
if (Test-Path $tools) {
    $env:JAVA_HOME = Join-Path $tools 'jdk'
    $env:ANDROID_HOME = Join-Path $tools 'android-sdk'
    $env:GRADLE_USER_HOME = Join-Path $tools 'gradle-home'
    $env:ANDROID_USER_HOME = Join-Path $tools 'android-home'
}
& (Join-Path $PSScriptRoot 'gradlew.bat') -p $PSScriptRoot --no-daemon testDebugUnitTest assembleRelease
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$dist = Join-Path $root 'dist'
New-Item -ItemType Directory -Force $dist | Out-Null
$apk = Join-Path $dist 'zrust-native-test.apk'
Copy-Item (Get-ChildItem (Join-Path $PSScriptRoot 'build\outputs\apk\release\*.apk')).FullName $apk -Force
Write-Host "APK: $apk"
