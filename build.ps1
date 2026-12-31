# Builds dist\zrust.apk, and dist\zrust-test.apk with made-up data, which installs beside it.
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
$env:GRADLE_USER_HOME = Join-Path $tools 'gradle-home'
$env:ANDROID_USER_HOME = Join-Path $tools 'android-home'
if (-not $env:ANDROID_NDK_ROOT) {
    $env:ANDROID_NDK_ROOT = Join-Path $env:LOCALAPPDATA 'Android\Sdk\ndk\27.2.12479018'
}
$env:ANDROID_NDK_HOME = $env:ANDROID_NDK_ROOT
$env:PATH = @(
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
$env:RUSTFLAGS = '-C link-arg=-Wl,-z,max-page-size=16384'

Push-Location $root
& cargo apk2 -- build --release --target aarch64-linux-android --lib
Pop-Location
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'target' }
$android = Join-Path $root 'android'
$library = Join-Path $android 'build\rust\arm64-v8a'
New-Item -ItemType Directory -Force $library | Out-Null
Copy-Item (Join-Path $target 'aarch64-linux-android\release\libzrust.so') $library -Force

& (Join-Path $android 'gradlew.bat') -p $android --no-daemon testDebugUnitTest assembleDebug assembleRelease
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$dist = Join-Path $root 'dist'
New-Item -ItemType Directory -Force $dist | Out-Null
$apks = Join-Path $android 'build\outputs\apk'
Copy-Item (Join-Path $apks 'release\zrust-release.apk') (Join-Path $dist 'zrust.apk') -Force
Copy-Item (Join-Path $apks 'debug\zrust-debug.apk') (Join-Path $dist 'zrust-test.apk') -Force
Write-Host "APKs: $dist\zrust.apk, $dist\zrust-test.apk"
