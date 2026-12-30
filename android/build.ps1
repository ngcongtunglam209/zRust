# Builds the Kotlin interface: dist\zrust-kotlin.apk with the Rust core, which replaces zrust on a phone, and
# dist\zrust-kotlin-test.apk with made-up data, which installs beside it. ..\build.ps1 still builds the released app.
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$tools = Join-Path $root 'tools'

$env:TEMP = Join-Path $root '.tmp'
$env:TMP = $env:TEMP
$env:TMPDIR = $env:TEMP
New-Item -ItemType Directory -Force $env:TEMP | Out-Null
if (Test-Path $tools) {
    $env:CARGO_HOME = Join-Path $tools 'cargo-home'
    $env:JAVA_HOME = Join-Path $tools 'jdk'
    $env:ANDROID_HOME = Join-Path $tools 'android-sdk'
    $env:GRADLE_USER_HOME = Join-Path $tools 'gradle-home'
    $env:ANDROID_USER_HOME = Join-Path $tools 'android-home'
    $env:PATH = @(
        (Join-Path $tools 'mingw64\bin'),
        (Join-Path $tools 'cmake\bin'),
        (Join-Path $tools 'ninja'),
        (Join-Path $tools 'cargo-tools\bin'),
        $env:PATH
    ) -join ';'
}
if (-not $env:ANDROID_NDK_ROOT) {
    $env:ANDROID_NDK_ROOT = Join-Path $env:LOCALAPPDATA 'Android\Sdk\ndk\27.2.12479018'
}
$env:ANDROID_NDK_HOME = $env:ANDROID_NDK_ROOT
$env:RUSTFLAGS = '-C link-arg=-Wl,-z,max-page-size=16384'

Push-Location $root
& cargo apk2 -- build --release --target aarch64-linux-android --lib --no-default-features --features kotlin-ui
Pop-Location
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'target' }
$library = Join-Path $PSScriptRoot 'build\rust\arm64-v8a'
New-Item -ItemType Directory -Force $library | Out-Null
Copy-Item (Join-Path $target 'aarch64-linux-android\release\libzrust.so') $library -Force

& (Join-Path $PSScriptRoot 'gradlew.bat') -p $PSScriptRoot --no-daemon testDebugUnitTest assembleDebug assembleRelease
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$dist = Join-Path $root 'dist'
New-Item -ItemType Directory -Force $dist | Out-Null
$apks = Join-Path $PSScriptRoot 'build\outputs\apk'
Copy-Item (Join-Path $apks 'release\zrust-release.apk') (Join-Path $dist 'zrust-kotlin.apk') -Force
Copy-Item (Join-Path $apks 'debug\zrust-debug.apk') (Join-Path $dist 'zrust-kotlin-test.apk') -Force
Write-Host "APKs: $dist\zrust-kotlin.apk, $dist\zrust-kotlin-test.apk"
