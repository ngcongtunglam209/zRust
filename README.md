# zrust

Unofficial, Android-only Zalo client experiment in Rust.

This is a third-party project, not affiliated with or endorsed by Zalo or VNG.
Zalo's protocol is undocumented and can change or lock accounts that use
third-party clients. Use it only on an account you can afford to lose and only
where you are authorised to do so.

## No trackers

zrust does not and will not include ads, analytics, crash reporting or any other
tracker. It connects only to servers used for sign-in and chat. Sign-in
requires registering a device ID with Zalo; zrust uses a random one, not your
phone's advertising ID or IMEI. Zalo can still see what reaches its servers, such
as your account, IP address and messages.

## What works in this milestone

- Android app with a touch UI built in Rust using Slint.
- Phone-number + password sign-in through Zalo's **mobile app** login endpoints
  taken from the supplied Android APK, not the desktop/web API.
- Zalo's required mobile device registration (`centralized.zaloapp.com`,
  `/id/mobile/android`) so the client presents an Android device identity.
- Password login with Zalo's Android password cipher.
- Native security-question challenge with selectable answers and retry.
- H5 friend-selection verification challenge with friends' pictures. A wrong
  answer reloads the list so you can choose again.
- Captcha image display and retry when Zalo returns a captcha bitmap.
- Main screen after sign-in showing recent conversations and their latest
  message preview (groups and one-to-one threads), with a refresh button while live
  updates or loading fail.
- Tap a conversation to read its messages (photos and
  stickers are shown; files, voice and video are labels). In groups and My Cloud, scrolling near the top loads older messages,
  as far back as Zalo's server keeps them. This is tested on a real group; My
  Cloud answered that it had nothing older.
- Loaded messages are saved in the app's private data directory, unencrypted.
  One-to-one chats have no older-message loading, because Zalo's own app only
  does this for groups and My Cloud; their history builds up from what this app
  has loaded.
- Live updates while the app is on screen: it stays connected to Zalo's chat
  socket and updates the inbox and the open conversation when Zalo signals a new
  message. One-to-one messages sent while it was closed are requested on connect. There are no background notifications, and no "received" or "seen"
  receipts are sent.
- Send text messages in one-to-one chats, My Cloud and groups. A message counts as
  sent only when Zalo confirms it.
- Group member list with the owner and admins marked. If a group hides its
  members, people who are not the owner or an admin see only the owner, admins
  and themselves.
- Mobile message decryption using the session's `CrypKey`, and saved mobile
  device state for chat requests.
- Mobile session saved in the app's private data directory and restored on the
  next launch (not revalidated against Zalo until a future feature uses it).
- "Log out" asks Zalo to end the session and removes it from the phone, even if Zalo
  does not confirm. You choose whether to keep or delete the saved messages; kept
  ones stay until another account signs in. Zalo refused the
  first live try; the corrected request has not been tried yet.

The current build does not support QR fallback, SMS OTP, password reset,
registration, enterprise login, older one-to-one history, sending anything
other than text,
media loading, or two-factor flows not represented by the
challenges above. Zalo may still reject an untrusted device or require a flow
this build does not implement; in that case it shows Zalo's error and asks you
to start over.

## Protocol note

The login protocol was ported from the supplied Zalo Android APK
(`26.12.02.r1`, version code `261202911`), with the mobile device-registration
and H5 flow cross-checked against the MIT-licensed reference implementation at
[`hafphongg/zalo-api`](https://github.com/hafphongg/zalo-api). The app now calls:

- `GET  https://register.zaloapp.com/api/register/activeAccountByPassword`
- `POST https://register.zaloapp.com/api/register/activePasswordWithQuestion`
- `GET  https://register.zaloapp.com/api/register/verifyAccount`
- `POST https://register.zaloapp.com/api/login/doLogout`
- `POST https://centralized.zaloapp.com/id/mobile/android` (ZAID device identity)
- Zalo's H5 `/verify/v3/api/...` endpoints when Zalo asks to verify friends
- `POST https://fe-mc.chat.zalo.me/api/cm/femc` (recent one-to-one messages)
- `POST https://fe-gr-chat.zalo.me/api/preload` (recent conversation previews)
- `POST https://fe-gr-chat.zalo.me/api/cm/mfetch` (older group messages)
- `GET  https://group.api.zaloapp.com/group/list` (group names)
- `GET  https://group.api.zaloapp.com/group/info` (group members)
- `GET  https://tapi.api.zaloapp.com/api/contact/getProfile` (one-to-one titles)
- Zalo's chat socket (TCP, servers from the login response) for live updates

Requests use Android app type `2`, `client_type=1`, distributor `GOO`, app
version `261202911`, an Android device profile, and encrypted parameters signed
with the mobile API key. The password field uses AES-128-ECB with the APK's
zero-padding rule (not PKCS#7). The chat REST layer was cross-checked against
[`hailinhmacduc/ZolaKit-Swift`](https://github.com/hailinhmacduc/ZolaKit-Swift);
the mobile session's `CrypKey` decrypts protected message text. The login
response's `zcid` is now saved with the session; a generated device `zcid` was
accepted for the already-saved session and is persisted for chat.

The previous desktop/web implementation in `vendor/zalo-proto` is **not linked
into this build** and is not registered in `Cargo.toml`; it is retained only as
historical reference. Zalo's device-registration host is part of the official
Android app's login path, not a third-party tracker. If an ad blocker blocks
`centralized.zaloapp.com`, login stops before the password is sent; allow that
host for this app.

The app ID is `app.zrust.unofficial`. It is not Zalo's `com.zing.zalo` ID.

## Current artifact

- APK: `dist\zrust.apk` (8,978,906 bytes)
- SHA-256: `1F3621EF75B84EF555DCB4C96B0D660D8E02E13384132DFC066B6541832046D0`
- ABI: `arm64-v8a`
- Android: minSdk 26 (8.0), targetSdk 34
- Signed with APK Signature Scheme v2 and v3 using the local debug key
- Native ELF segments are aligned for 16 KB Android page sizes

This artifact was installed and launched on a connected Samsung SM-G998U
(Android 15). A real-account sign-in completed on the phone:

- Zalo returned the H5 friend-selection challenge (`2048`); the app loaded its
  13 candidates, submitted the selected friends, and received an access token.
- `/api/register/verifyAccount` then returned `error_code: 0`.
- The app displayed "Signed in" and saved the mobile session.
- The main screen then loaded 6 mobile groups and 31 messages across 2 active
  conversations, including decrypted message previews.

A deliberately invalid password returned Zalo's `2017` response with the busy
state clearing normally. The native security-question and captcha flows still
need live-account testing.

## Install

With USB debugging enabled and the phone connected:

```powershell
& "$env:LOCALAPPDATA\Android\Sdk\platform-tools\adb.exe" install -r .\dist\zrust.apk
```

## Build on Windows

The build uses portable tools under `tools/` (not checked into git), Rust with
the `aarch64-linux-android` target, and Android NDK 27.2.12479018. The existing
NDK under `%LOCALAPPDATA%\Android\Sdk\ndk` is reused. Set `ANDROID_NDK_ROOT` if
it lives elsewhere.

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\build.ps1
```

The script points Cargo at the workspace-local tool cache and temp directory,
creates the standard Android debug keystore in `signing/` if it is missing,
builds and signs the release APK, and copies it to `dist\zrust.apk`. This local
artifact is signed with a debug key; replace it with your own release keystore
before distributing the app.

The APK targets `arm64-v8a`, Android 8.0+ (minSdk 26, targetSdk 34), and links
native code with 16 KB page alignment.

The portable tools were downloaded for this workspace from:

- Eclipse Temurin JDK 21 (Adoptium)
- Android SDK Platform 34 and Build-Tools 36.0.0 (Google)
- WinLibs MinGW-w64 GCC 16.2.0
- CMake 3.30.5 and Ninja 1.12.1

## Checks

```powershell
cargo test
```

Host tests cover password encryption padding and key derivation, ZAID signatures,
request signatures, phone normalization, challenge parsing, mobile chat request
data decryption, message parsing, group preview construction, private file
handling, and a chat-socket sign-in against a local fake server. The release APK is checked with `apksigner verify` and
`aapt2 dump badging`. Android-specific behaviour still needs the connected phone.

## Licensing

App code is GPL-3.0-only because it uses Slint's GPL option. The mobile protocol
references (`hafphongg/zalo-api` and `hailinhmacduc/ZolaKit-Swift`) are
MIT-licensed; their attributions and licences are recorded in
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). The unused `vendor/zalo-proto`
reference is also MIT-licensed. If you need a non-GPL app, replace the UI
toolkit or obtain an appropriate Slint licence.

Never reuse Zalo's package name, signing key, icons, fonts, or bundled native
libraries in this project.
