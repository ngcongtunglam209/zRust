# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

@AGENTS.md

## What this is

`zrust`: an unofficial, Android-only (arm64-v8a) Zalo client in Rust with a Slint UI. The current milestone is phone + password login and a read-only recent-conversations main screen; README.md lists what is and is not supported.

## Commands

Windows, PowerShell. Build and sign the release APK, copied to `dist\zrust.apk`:

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\build.ps1
```

Install on a connected phone:

```powershell
& "$env:LOCALAPPDATA\Android\Sdk\platform-tools\adb.exe" install -r .\dist\zrust.apk
```

Read the running app's logs:

```powershell
$adb="$env:LOCALAPPDATA\Android\Sdk\platform-tools\adb.exe"; & $adb logcat "--pid=$(& $adb shell pidof app.zrust.unofficial)"
```

Host tests need the environment `build.ps1` sets up for itself. Without it, bare `cargo test` fails with `dlltool.exe: program not found`, or `Cannot create temporary file` if `TEMP` is not redirected:

```powershell
$t="$PWD\tools"; $env:TEMP=$env:TMP=$env:TMPDIR="$PWD\.tmp"; $env:CARGO_HOME="$t\cargo-home"; $env:PATH="$t\mingw64\bin;$t\cmake\bin;$t;$env:PATH"
cargo test                          # app crate
cargo test password_encryption      # APK password-padding vector
```

- Host `cargo test` compiles `src/mobile.rs`, `src/store.rs`, and `ui/app.slint` (through `build.rs`), but not `src/android.rs`, which is `cfg(target_os = "android")`. Only the APK build type-checks the Android state machine, and behaviour needs a physical device.
- The host build's ~33 dead-code warnings are expected: the only caller of most of `src/mobile.rs` is `src/android.rs`. Do not delete "unused" items there on the strength of those warnings.
- `analysis/`, `tools/`, `signing/`, `dist/` and `target/` are git-ignored, so a root search skips them. To search the decompiled APK, pass `analysis/` as the path.

## Architecture

- `src/lib.rs`: `android_main` entry point (NativeActivity, no Java/Kotlin code). The Android manifest is generated from `[package.metadata.android]` in `Cargo.toml` by `cargo apk2`.
- `src/store.rs`: platform-neutral private file I/O (mode 0600), used for the mobile advertising ID and `zalo-session.json` in the app's internal data directory.
- `ui/app.slint`: a single `AppWindow`. Screens are switched by the `signed-in`, `show-question` and `show-captcha` properties; `busy`, `error` and `status` drive feedback.
- `src/mobile.rs`: host-testable mobile protocol client. It handles ZAID Android device registration, request signing/encryption, the password cipher, native security questions, H5 friend verification, captcha parsing, response parsing, and the mobile chat REST inbox. Keep crypto/message-parser vectors in its tests.
- `src/android.rs`: Android-only state machine connecting the UI to `src/mobile.rs`. It owns the login `Attempt`, the inbox load, and session persistence.
- `vendor/zalo-proto`: old desktop/web implementation, retained for reference; do not link it. `analysis/` holds the APK decompile and mobile reference material.
- `APK_ANALYSIS.md`: protocol findings behind `src/mobile.rs` (request fields, Zalo error codes, live-login observations). Read it before changing a request or challenge.

### Login flow (`src/android.rs`)

UI callback -> `start_attempt(Step)` -> Tokio `RUNTIME` -> `finish_attempt` -> `handle_response` -> `UiEvent` -> `slint::invoke_from_event_loop` -> `apply_event`. Async code never touches the UI directly; it returns a `UiEvent`.

On every fresh attempt the app registers a ZAID Android device identity. It then sends a `GET` to `/api/register/activeAccountByPassword` with Android app parameters. Zalo can answer with a native security question, an H5 friend-selection challenge, or a captcha bitmap. Challenge state (device profile, question choices, selected answers, `pwd_token`, captcha token/answer, H5 secure URL/session token, verification token) is carried between steps in the shared `Attempt` mutex, in memory only.

- `Step` is what the user just submitted; `Attempt.mode` picks the endpoint. A captcha can interrupt any mode, so `Step::Captcha` retries the current mode's request.
- `finish_attempt` works on a clone of `Attempt` and writes it back only when the final request returns a response, so a transport error leaves the previous step's state for a retry. The exception is an accepted H5 answer: its token is saved before `verifyAccount`, and changing the selection discards it (`VerifyAccount` goes back to `H5`).
- A wrong H5 answer comes back as `error_code: -1003` with an empty message. `ask_h5_question` then fetches the question again on the same H5 session and replaces the list.
- Choice pictures (`thumb`/`avatar`) load after the question is shown and are matched to rows by URL. They are optional: a failure must never block sign-in.
- `handle_response` recognises challenges by the fields in the response, not by error code: the same H5 challenge has been seen under different codes.
- Phone and password are re-read from the UI on every step, so do not clear them while a challenge is showing.

The app is a **mobile** client, not desktop/web: `type=2`, `client_type=1`, distributor `GOO`, app version `261202911`. The password cipher uses the APK's AES-128-ECB zero-padding rule, not PKCS#7. The mobile advertising ID is persisted in `mobile-advertising-id`; the completed session is in `zalo-session.json`.

A restored session is only read from disk, not revalidated with Zalo.

### Inbox flow (`src/android.rs` + `src/mobile.rs`)

After sign-in or session restore, `load_messages` reads the saved session and calls `mobile::MobileClient` to load the group list, recent one-to-one messages (`femc`), and preload previews. Group names and message sender names become conversation titles; a profile lookup fills unresolved one-to-one titles. Message text with `mcrypt=1` is decrypted with the session's `CrypKey`. The UI gets `UiEvent::Messages` and renders `MessageItem` previews.

Chat REST uses the mobile session's `session_key` and `zcid`, not the desktop web cookie/session path. The login response does not include `zcid`, so `zcid` is now persisted with `SavedSession` on sign-in; an older saved session gets a generated `zcid` for chat. Do not log session tokens, `CrypKey`, message text, or friend names.

## Constraints

- Log only response shapes (keys, lengths, counts) and prompt/error text, as `log_question_shape` does; never tokens, passwords or friend names.
- `slint` and `slint-build` are pinned to the same exact version; bump them together.
- App code is GPL-3.0-only because of Slint's GPL option.
- Never reuse Zalo's package name, signing key, icons, fonts or bundled native libraries. `analysis/` and the `.apkm` are reference material only.
- Android TLS uses bundled Mozilla roots through `webpki-root-certs`; do not replace this with the JVM verifier without packaging its support.
- `dist/zrust.apk` is signed with a local debug key and is not for distribution.
