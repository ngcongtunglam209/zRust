# Zalo APK — technical read

Source: `com.zing.zalo_26.12.02.r1-261202911_2arch_3dpi_2cd1f44d9f3a8ecb550a5586a80decae_apkmirror.com.apkm` (105,347,461 bytes), an APKMirror `.apkm` split bundle, not a single APK.

## Identity

- App: Zalo, package `com.zing.zalo`
- Version: `26.12.02.r1`, version code `261202911`
- Release date in bundle metadata: 2026-12-25
- SDK: minSdk 24 (Android 7.0), targetSdk 37, compileSdk 37
- ABI splits: `arm64-v8a`, `armeabi-v7a`
- Density splits: `mdpi` (160), `xxhdpi` (480), `xxxhdpi` (640)
- Application class: `com.zing.zalo.MainApplication`
- Launcher: activity-alias `com.zing.zalo.ui.SplashActivity` → `com.zing.zalo.ui.ZaloLauncherActivity`

## What is inside

- 7 DEX files, about 55 MB uncompressed
- 54,541 class definitions and 344,028 referenced strings
- 5,834 class definitions under the `com/zing/zalo/...` prefix alone
- 40 native `.so` files per ABI
- 36 activities, 10 activity-aliases, 19 receivers, 31 services, 9 providers
- Broad permissions: contacts, phone/accounts, camera, microphone, location, storage, notifications, overlay, Bluetooth, billing, etc.

Main code groups visible in DEX: Zalo app code, BouncyCastle crypto, Kotlin coroutines, AndroidX/Jetpack (CameraX, Media3, Room, WorkManager), Google Play Services/Firebase/ML Kit/billing, Cocos2d-x, and `com.adtima` ads.

Key native libraries include `libzrtc.so` (calls/RTC), `libzinstant.so`, `libzalosqlite.so`, `libznetwork.so`, `libzmedia.so`, `libcocos2dcpp.so`, `libcurl.so`, FFmpeg codecs (`libavcodec.so`, `libavformat.so`, ...), x264/openh264/opus, and `libjpegturbo.so`. Most are proprietary Zalo C/C++ libraries; some are third-party media components.

Assets total 758 entries: fonts, emoji JSON, Lottie animations, shaders, SVGs, QR assets, `assets/www`, etc.

## Rust already in the APK

Three native libraries are Rust-built:

- `lib/arm64-v8a/libzproto_sync_ffi.so`
- `lib/arm64-v8a/libzproto_trust_ffi.so`
- `lib/arm64-v8a/libzproto_backup_jni.so`

They are narrow protocol/crypto helpers, reached from Java through JNI/FFI. Embedded paths show a Rust 1.83.0 toolchain; crates visible in strings include `curve25519-dalek`, `ed25519`, `blake3`, `hkdf`, `cipher`, `jni`, `zeroize`, and `base64`.

Exports cover things like `zproto_sync2_encrypt_message`, `zproto_trust_verify_device_list`, `zproto_trust_generate_keypair`, and backup key/session helpers. This is not a Rust app: the UI, messaging, storage orchestration, and nearly all feature logic are Java/Kotlin plus C/C++. The Rust code is only a protocol/crypto layer.

## Local build environment

- Rust 1.101.0, with `aarch64-linux-android` and `x86_64-linux-android` targets installed
- Android NDK 27.2.12479018 under `C:\Users\Administrator\AppData\Local\Android\Sdk\ndk`
- No Android `platforms` or `build-tools` installed, no Gradle, no `cargo-ndk`/`cargo-apk`, no `adb`
- NDK exists, but a runnable Rust APK will need SDK platform/build-tools plus a packaging path (cargo-ndk + Gradle, or a generated APK pipeline)

## Realistic scope

A complete Rust reimplementation of Zalo from this APK is not a small project. The APK contains no source, the feature surface is large (chat, groups, calls/RTC, stories, media, cloud, ads, multi-device sync, notifications, trust/login flows), and several services exist only in proprietary binary form. Server-side protocols and APIs are not present in the APK and would have to be observed/reverse-engineered, subject to Zalo's terms and applicable law.

A sensible initial target is a new, clearly unofficially branded Rust Android app with one bounded feature. Two viable shapes:

1. **Rust-first Android UI shell**: Rust + `android-activity`/`ndk` + a Rust UI toolkit (e.g. egui/Slint), original assets, local SQLite, mock data. Deliverable within a short iteration; proves the build and UI.
2. **Rust core + Kotlin/Java UI**: keep Android-native UI and reuse patterns from the APK, write networking/storage/crypto in Rust behind JNI. Easier Android integration, still a substantial app.
3. **Protocol-compatible client for Zalo servers**: possible only as a focused reverse-engineering project. Needs a chosen feature, a lawful basis and acceptance that authentication/device-trust/anti-abuse checks or server changes may block it. Do not reuse the bundled `libzproto_*.so` binaries or APK assets in a redistributed build.

## Legal and packaging constraints

Zalo's code, name, icons, assets and signing key are proprietary. Do not distribute a modified APK, reuse the `com.zing.zalo` package ID or signature, bundle Zalo assets/fonts/native libraries, or present the result as official. Use a new package ID, own branding and original/licensed assets. Reverse engineering and third-party client access can violate the app's terms even where local law permits inspection; get permission or legal advice before shipping anything that connects to Zalo servers.

## Recommendation

Start with option 1 or 2 and a single feature slice. Confirm which Zalo behavior must work and whether real Zalo-server interoperability is required before writing code.

## Chosen implementation (mobile login)

The app now uses the mobile endpoints and request shapes found in this APK:

- Package `app.zrust.unofficial`, label `zrust`, ABI `arm64-v8a`
- Slint UI for phone/password entry, native security questions, H5 friend
  selection, and captcha images
- Android app identity: `type=2`, `client_type=1`, distributor `GOO`, app
  version `261202911`, model `SM-G998U`, Android 15 device profile
- ZAID device registration at `centralized.zaloapp.com/id/mobile/android`.
  This is required: the same login attempt with a synthetic device token
  returned `2026 Invalid client`.
- Mobile login request chain below; no desktop `zalo-proto` dependency is linked
- Device identity and the mobile session are saved in the app's private data
  directory
- No Zalo assets, fonts, package ID, signing key, or native binaries copied from
  the APK

### Mobile login flow observed in the APK

1. `LoginView.Q6` builds the password with `zy20.a(md5(CoreUtility.a + E164
   phone)[5:21], password)`, then calls `oxv.d`. That method calls
   `/api/register/activeAccountByPassword` with `phone_num`, the encrypted
   `password`, empty question fields, `checkActiveCode=1`, `source_type=1`,
   `client_version`, `protover=1`, a fresh `ckeyset`, captcha fields, and
   `log_disk`. The Rust port sends it as `GET`, like the reference client; the
   APK's own HTTP method was not confirmed.
2. APK password encryption is AES-128-ECB with **zero padding**, adding a zero
   block when the password length is a multiple of 16. It is not PKCS#7. Using
   PKCS#7 makes Zalo return `2017 Password incorrect` for a correct password.
3. Error codes `2058`, `2033`, and `2036` carry a `question` object. The APK
   opens `SecurityQuestionView` and submits `question_type`, `answer_type` and
   comma-separated `answer_value` to
   `/api/register/activePasswordWithQuestion`, retaining the password,
   `pwd_token`, and any solved captcha fields.
4. Error code `2060` carries `secureUrl` and `sessionToken` for the H5
   friend-verification flow. After answering it, the returned token is sent to
   `/api/register/verifyAccount` with the phone, encrypted password, `pwd_token`,
   and `verificationToken`.
5. A captcha response can carry `captchaBitmap` (base64) and `captchaToken`.
   The answer is retried with `captcha_value` and `captcha_token`.

### Live login observation (2026-12-30)

On a real Samsung SM-G998U account, the friend-selection challenge arrived as
`error_code: 2048` (the APK has a matching `2048` branch that also calls
`gk00.d`). The H5 `seq/get-question` response had
`data = {access_token: null, choices: [...13 entries...], enabled_qr: false,
question_type: 2}`. It contained no prompt text or explicit required count, so
the Rust client supplies a generic "select friends you know" hint. Submitting
the selected friends returned `data.access_token`; calling
`/api/register/verifyAccount` with it returned `error_code: 0`, and the app
saved the mobile session.

Each choice is `{thumb, title, value}`; all 13 had a picture. A wrong selection
makes `seq/answer` return `error_code: -1003` with an empty message and no data.
Calling `check-session` and `seq/get-question` again on the same session returns
a fresh question, and a correct answer to that one completes the sign-in.

### Mobile inbox (main screen, 2026-12-30)

The APK's chat path is implemented mostly in native/socket code, so the Rust
inbox uses the mobile REST endpoints documented by the MIT-licensed
`hailinhmacduc/ZolaKit-Swift` reference and verified against the real Android
session:

- `POST https://fe-mc.chat.zalo.me/api/cm/femc`
- `POST https://fe-gr-chat.zalo.me/api/preload`
- `GET https://group.api.zaloapp.com/group/list`
- `GET https://tapi.api.zaloapp.com/api/contact/getProfile`

The login response supplied `CrypKey` (16 bytes after Base64), `keySet`,
`socketServers`, `session_key`, and `user_id`. It did **not** contain the `zcid`
used for the login request. A newly generated mobile `zcid` was accepted for
the already-saved chat session and persisted in the app session file; future
logins save the login `zcid`.

In a live run, the inbox fetch returned 6 mobile groups, 11 FEMC messages, and
20 preload messages. After parsing/decryption, those messages belonged to two
active threads. Group names came from the group list; one 1-1 title remained a
`UID` because no name was available. Message text with `mcrypt=1` is an
AES-128-CBC envelope decrypted with `CrypKey`; plain messages are used directly.

The Rust port is in `src/mobile.rs`; `src/android.rs` drives the UI state
machine. Host tests cover the APK password-padding vector, ZAID signature,
request signature, ZCID key derivation, phone normalization, and challenge
parsing, plus chat request-data decryption, message parsing, and conversation
preview construction. A real login with the H5 friend challenge, final account
verification, and the mobile inbox load have been performed; native
security-question, captcha, and deeper chat-history branches still need
live-account coverage.
