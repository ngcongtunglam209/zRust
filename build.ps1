$ErrorActionPreference = 'Stop'
$root = $PSScriptRoot
$tools = Join-Path $root 'tools'

$env:TEMP = Join-Path $root '.tmp'
$env:TMP = $env:TEMP
$env:TMPDIR = $env:TEMP
New-Item -ItemType Directory -Force $env:TEMP | Out-Null

$env:CARGO_HOME = Join-Path $tools 'cargo-home'
$env:JAVA_HOME = Join-Path $tools 'jdk'
$env:ANDROID_HOME = Join-Path $tools 'android-sdk'
if (-not $env:ANDROID_NDK_ROOT) {
    $env:ANDROID_NDK_ROOT = Join-Path $env:LOCALAPPDATA 'Android\Sdk\ndk\27.2.12479018'
}
$env:ANDROID_NDK_HOME = $env:ANDROID_NDK_ROOT
$env:PATH = @(
    (Join-Path $env:JAVA_HOME 'bin'),
    (Join-Path $env:ANDROID_HOME 'build-tools\36.0.0'),
    (Join-Path $tools 'mingw64\bin'),
    (Join-Path $tools 'cmake\bin'),
    (Join-Path $tools 'ninja'),
    (Join-Path $tools 'cargo-tools\bin'),
    $env:PATH
) -join ';'

$keystore = Join-Path $root 'signing\debug.keystore'
if (-not (Test-Path $keystore)) {
    New-Item -ItemType Directory -Force (Split-Path $keystore) | Out-Null
    & (Join-Path $env:JAVA_HOME 'bin\keytool.exe') -genkeypair -keystore $keystore `
        -storepass android -alias androiddebugkey -keypass android `
        -dname 'CN=Android Debug,O=Android,C=US' -keyalg RSA -keysize 2048 -validity 10000
    if ($LASTEXITCODE -ne 0) { throw 'could not create debug keystore' }
}
$env:CARGO_APK_RELEASE_KEYSTORE = $keystore
$env:CARGO_APK_RELEASE_KEYSTORE_PASSWORD = 'android'
$env:RUSTFLAGS = '-C link-arg=-Wl,-z,max-page-size=16384'

& cargo apk2 build --release --target aarch64-linux-android --lib
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$apk = Get-ChildItem (Join-Path $root 'target') -Recurse -Filter 'zrust.apk' |
    Where-Object { $_.FullName -match '\\release\\' } |
    Sort-Object LastWriteTime -Descending |
    Select-Object -First 1
if (-not $apk) { throw 'release APK was not found under target\' }
$dist = Join-Path $root 'dist'
New-Item -ItemType Directory -Force $dist | Out-Null
Copy-Item $apk.FullName (Join-Path $dist 'zrust.apk') -Force
Write-Host "APK: $(Join-Path $dist 'zrust.apk')"
