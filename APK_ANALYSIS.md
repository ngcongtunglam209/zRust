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
- Android NDK 27.2.12479018 under `%LOCALAPPDATA%\Android\Sdk\ndk`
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
- UI for phone/password entry, native security questions, H5 friend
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

### Two-step verification (2027-01-02)

Seen on a real account with a new device: `error_code: 2048`, message "Need verify account", and `data` with only
`secureUrl` and an **empty** `sessionToken`. The address is `https://zm-verification-center.zaloapp.com/2fa?session=…&lang=vi`.
Zalo's app opens it in a web view; its scripts are `/static/js/2fa.js`, `otp_input.js` and `zotp.js`. Every request
keeps the query of the address.

- `GET /2fa`: HTML with one `login-button` per way to receive a code, its number in `method`. 1 is a recently used
  device, 2 the email, 3 the phone number, 6 to 8 calling Zalo (the number to call is only in the page `/otp-input`).
  There is no request that lists them as JSON.
- `POST /api/v1/2fa/methods` with `{"method": 2}` sends a code, and another one when repeated. `data` is an empty string.
- `POST /api/v1/2fa/verify` (the page adds `method=2` to the query) with `{"method": 2, "code": "123456"}` returns
  `{"verificationToken", "verificationType": 1}`.
- Type 1: the token goes to `/api/register/verifyAccount`. Type 2: Zalo's app sends the password again. Only type 1 was seen.
  zrust signed in this way, with an empty `pwd_token`, because Zalo sent none.
- From the scripts, not seen: -1003 wrong code, 102 expired, -1001 too many codes, -1002 blocked. The page offers another
  code after 15 minutes for the email and 5 for the others.

### Mobile inbox (main screen, 2026-12-30)

The APK's chat path is implemented mostly in native/socket code, so the Rust
inbox uses the mobile REST endpoints documented by the MIT-licensed
`hailinhmacduc/ZolaKit-Swift` reference and verified against the real Android
session:

- `POST https://fe-mc.chat.zalo.me/api/cm/femc`
- `POST https://fe-gr-chat.zalo.me/api/preload`
- `GET https://group.api.zaloapp.com/group/list`
- `GET https://tapi.api.zaloapp.com/api/contact/getProfile`

`/group/list` is asked with `avatar_size` 120. Not seen yet: the field of the group's picture. zrust
tries `avt`, `avatar` and `fullAvt`; if no group has one, the log line `No group has a picture` names
the fields that came, without values.

The members in the answer to `/group/info` have a picture in `avatar`: the APK reads it beside `id` and `dName`
from `currentMems` in a push about a group (`vjh.r`), and the desktop code in `vendor/zalo-proto` has it too.
That the answer over HTTP has it as well is not seen yet; the log line `Group members:` has `pictures=`. zrust
uses it for senders who are not friends, and `avt` of the profile for one-to-one chats.

`/api/contact/getProfile` also fills the profile screen. The official app reads profiles
over the socket instead (command 151, sub-command 4). The field names are those of the APK's
`ContactProfile` and of ZolaKit's recorded answer: `dpn` (name), `uname` or `usr`, `stt`
(introduction), `ged` (0 male, 1 female), `sdob` (birthday as text), `avt`, `avt_full`, `cover`,
`phone`, `phone_status`, `type` (bit 0: official account) and `account_type` (2: business). The APK
takes a missing `ged` as 0; zrust shows no gender then. Not seen yet: which of them the answer to
zrust has, whether `avatarSize` 240 is honoured, and whether `phone` is filled for strangers. The log
line `Profile answer:` tells, without values.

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

The Rust port is in `src/mobile.rs`; `src/app_core.rs` drives the UI state
machine. Host tests cover the APK password-padding vector, ZAID signature,
request signature, ZCID key derivation, phone normalization, and challenge
parsing, plus chat request-data decryption, message parsing, and conversation
preview construction. A real login with the H5 friend challenge, final account
verification, and the mobile inbox load have been performed; native
security-question, captcha, and deeper chat-history branches still need
live-account coverage.

### Chat socket (live updates, 2026-12-30)

The login response's `socketServers` (`host`, `port`, `pubKey`) and `keySet` are
enough to open the chat socket. Framing and encryption follow the two reference
clients: a pseudo-HTTP preamble, then command 1/5 sealed with the key set and
again with an X25519 key; later frames use the key set only. The APK builds this
packet in native code, so platform type `1`, the bare model name as device
string and network type `1` are assumptions. Zalo accepted them on the phone,
and answered command 2/2 pings. Opening a second socket for the same session
makes Zalo push command 3 to the first one and close it.

A one-to-one message arrived as command 101, but `femc` and `preload` still
returned the same messages afterwards, so such messages have to be read from the
socket. Command 121 with the newest known message ID (8 bytes) and a page size
(1 byte) asks for missed ones. Zalo answered with `e`, `hasMore`, `last`,
`lastMsgId` and `msg[]{text,ts}`. The first answer ignores the given ID: it repeats
every message that was never confirmed as delivered, and zrust confirms none.

### Pushes through Firebase (2027-01-01)

Read in the APK (`mjv.d`, `sej`, `oxv.S2`, `ijv.b`, `kos.p`, `RequestBase`), and seen on a real account where noted:

- Registering: `GET https://talk-m.zaloapp.com/api/fcm`, not encrypted, signed with `sig`: `method=submitToken`,
  `type=1`, `token`, `extType=fcm`, `source` (1 no earlier token, 2 changed, 3 the same after 7 days), and the
  session's `sign`. `type=2` unregisters, with `extType` but no `token` and no `source` (untried). Zalo answers 0 even to
  a token that is not one (seen), so its answer proves nothing.
- Google's library deletes a token with the same request to Play services plus `delete=1`. Its proof lasts a
  limited time; `POST .../installations/<fid>/authTokens:generate` with `Authorization: FIS_v2 <refreshToken>`
  gives a new one, and 401 or 404 means that Google no longer knows the installation.
- The old broadcast `com.google.iid.TOKEN_REQUEST` gave only 9 characters, no token (seen). Play services give
  one through their service `com.google.android.c2dm.intent.REGISTER`.
- A push has the extras `cmd`, `content` and `ack_data`. Command 1635 only wakes the app; it came about once a
  second while a call rang (seen). Command 101 came with 718 characters of content (seen), not read by zrust.
- `content` is JSON; its `data` is masked with a fixed key, the frame size and the sender, as on the socket, so
  it hides nothing from Google.
- The app reports `ack_data` to `outapp-notifack.zaloapp.com`. zrust never does.
- Once zrust's token was registered, no push for Zalo's own app on the same phone was seen. That Zalo keeps one
  token per account is a guess that fits.

### When Zalo ends the session (2026-12-31)

Seen once on the phone, after the account signed in to Zalo's own phone app: every
socket sign-in was answered with a frame of wire type 6, `/group/list` answered 102
and `/api/cm/femc` answered -96. What they mean:

- Wire types 5 and 6, proven in the APK (`ZaloSocketUtils::decryptMsgV2x` in
  `libznetwork.so`): the same frames as 3 and 4, but opened with the X25519 key of
  the sign-in instead of the key set. That Zalo uses them when it cannot use the
  key set is a guess that fits. zrust opens them, which worked on the phone.
- Socket code -1, seen live once (2026-12-31): the refusal inside that type 6 frame for
  the ended session. `/group/list` answered 102 right after it, and zrust signed out.
  Whether -1 has other causes is not known, so it only makes zrust ask.
- Socket code -67, proven in the APK (`ZaloProcessMsg::Handle`): the app drops its
  key set and asks for a new one. So it does not mean that the session is over.
- 102 from a REST request, proven in the APK (`kem.M`, `RequestBase`, and the socket's
  HTTP fallback): "Session key error". The app signs in again by itself with its login
  token (`wuc.d`); some refusals of that (2001 to 2004, 2020, 2028) log the user out.
  zrust has no such renewal, so for zrust the session is over. Whether 102 also comes
  when a session is only old is not known; the text zrust shows allows for that.
- -96: only ZolaKit calls it an invalid session. No code that handles it was found in the APK's Java part.

zrust signs out only when `/group/list` answers 102 after a first sign of it: an earlier
102, a refused socket sign-in, or two failed connections in a row. -96, socket codes and
network failures alone never do it. It then removes the session file, keeps the
messages, and sends no log-out request.

### Log out (read from the APK, 2026-12-31)

- `oxv.a0`, called by the settings screens, sends `POST
  register.zaloapp.com/api/login/doLogout` (`TAPI_REGISTER_LOGOUT_URL`) with
  `phone_num`, `token`, `login_type` (0 phone, 1 e-mail) and `login_type_id`.
  For a phone account the ID is the phone number too.
- `kos.p` adds `api_key`, `session_key`, `sign`, `ts` (seconds), `clientType` and
  `clientVersion`, all as text. `RequestBase.r` encrypts them into `data` and sends
  a form of only `api_key`, `data` and `sig`.
- It sends no device fields. `u0s.b`, which adds `device_identifier` and the others
  to sign-in requests, is not used here.
- Headers: `zcid`, `v: v2`, `session_key`, `nretry`, and from `h4d.b` `platform: 1`,
  `clientVersion`, `networktype`, `operator` and `viewerkey`. zrust leaves out
  `viewerkey` and sends fixed values for the network and operator.
- `token` and `sign` come from the sign-in response (`gk00`).
- Clearing local data (`kdf`, "LogOutUseCase") is separate and sends no other
  log-out request that was found.
- First live try, 2026-12-31: Zalo answered `Invalid client`. That request had no
  `session_key` header, client headers or `ts`, and carried sign-in fields such as
  `client_type`, `call_id` and `encryptParams`. The request now follows the list
  above and has not been tried live.

### Older messages (read from the APK, 2026-12-30)

Live on the phone, `mfetch` returned page after page of 49 older group messages.
My Cloud's `femc` returned an empty page with `hasMore=false`, so its paging
direction is still unproven.

- `pxk.a(isGroup, isMyCloud)` gates paging in the chat view, so the APK pages
  back only in groups and My Cloud (`204278670`), never in one-to-one chats.
- Groups: `qyk.o` sends `POST fe-gr-chat.zalo.me/api/cm/mfetch` with
  `data = {gIds: [{gId, fGmi, fCmi, tGmi, tCmi, load: 1}]}`. `gId` is a string
  and unset bounds are omitted. `nxk.f()` treats a gap as valid only when the
  `t` ID is lower than the `f` ID, so `f` is the newer end. ZolaKit sends the
  opposite. The reply is `{groupMessages: [{gid, messages, hasMore}]}`
  (`sxf.t`).
- My Cloud: `oxv.j1` sends `/api/cm/femc` with `lastClientMsgId` and
  `lastGlobalMsgId` of the message to page back from. The reply is
  `{msg, hasMore, lastClientMsgId, lastMsgId, isOld}` (`wjm.a`).
- The APK can also ask over the chat socket: command 1853 (1854 when a reply
  had `isOld`), sub-command 2, with user type 5 for a person or 6 for a group
  (`oxv.K0`, `oxv.L0`). zrust does not use it.
- Tested live on 2026-12-30: 1853 with type 6 returned 50 older group messages.
  With type 5 and a friend's ID, Zalo answered code 0 but ignored the ID and
  returned the account's own My Cloud messages, from two different cursors. So
  the server gives no older one-to-one messages this way; the APK keeps them in
  its local database and restores them from a backup. Check `to` before trusting
  a type 5 answer.

### Sending text

`oxv.B3` in the APK and both reference clients build the same body: sub-command
(u16), property count (u8), properties, then the text. Encrypted one-to-one text
is `1`, a 16-byte IV, the length (u16) and AES-128-CBC with `CrypKey`, under
command 113 and sub-command 41. Plain group text is command 201, sub-command 1,
without that prefix. The 36-byte header adds the recipient ID, its type (3 user,
4 group) and the client message ID. zrust sends no optional properties.

In a live run Zalo answered command 113 with message type 4, code 0, the same
sequence number and no body. A My Cloud message was in `femc` right after; for
one-to-one messages command 102 (delivery update) followed. Command 201 to
a group was answered the same way.

### Recall, delete, reply and reactions (read from the APK, 2026-12-31)

Nothing here has been tried against Zalo. zrust uses the recall, the reply and the reactions, and
reads recalls, deletions, quotes and reactions; it does not send deletions. Numbers are
little-endian. "Client ID" and "global ID" are those of the message acted on.

**Recall** ("Thu hồi", `oxv.a3`; ZolaKit reads the same from the iOS app). Command 114 for
a person, 204 for a group, sub-command 2, message type 2. The header names the chat
(type 3 or 4) and holds the client ID; it does not ask for a receipt. The body is 28 bytes: chat
ID (i32), client ID (i64), global ID (i64), message type (i32), author's ID (i32). No
tracking field.

- Message types (`szg.g`): text 1 (also when it was sent as 41), voice 31, photo 32,
  sticker 36, video 44, file 46.
- ZolaKit differs in the header only: type 3 for groups too, and ID 0. Its recall has offline tests
  only, so the APK's header is the better guess.
- Success is an answer without an error and with `error_code` 0 or missing. ZolaKit
  insists on a JSON body with `error_code` 0. As no receipt is asked for, the answer is probably
  message type 3, which zrust's `deliver` does not count as sent.
- **Unproven, chosen by zrust** (`recall_confirmed`): only an answer with the same sequence number
  and command, code 0 and an explicit `error_code` 0 counts as recalled. An empty answer
  is reported as unconfirmed, and the message then stays readable until Zalo's own notice comes. If
  recalls work but are always reported so, this rule is too strict: the log has "Request answer".
- Error -105: the recipient's app does not support it.
- Only the author can recall, in groups too. The APK refuses after `chat_undo_time` seconds, a
  setting from Zalo, or 300 without it. The server's own limit is unknown; zrust has none and
  shows Zalo's refusal.
- My Cloud: `a3` would send it like one to a person. Whether the chat menu offers it there was not
  found; the media viewer does not.
- It needs the global ID. zrust holds 0 for its own one-to-one message until Zalo sends it back.

**A recall that arrives** is an ordinary item of type `chat.undo` with an ID of its own, in the
same lists as messages (`rh4`, `nyg.c`, `u6s.e`). `attach` holds `globalMsgId`,
`cliMsgId`, `srcId` (the author) and `deleteMsg` (1: remove the message without a trace).
The APK applies it only when its sender wrote the message, and remembers the target when it does
not hold the message yet. Whether `femc`, `mfetch` and `preload` still return the original text
afterwards is unknown, so a recalled message must stay recalled when it is loaded again.

**Delete** (`zmw.c`): command 118 for a person, 205 for a group, sub-command 3, message type 1,
no recipient in the header. The body is JSON: `cmi` (a new client ID), `il` and
`data: [{t, ti, si, di, cmi, gmi, mt}]`: kind, chat, author, recipient, client ID, global ID,
message type.

- `il` 1 deletes for this account only, on all its devices. `il` 2 deletes for everyone; the APK
  offers that to a group's owner and admins, for 1800 seconds unless Zalo sets another time.
- `t` 1 and 3 are one message with a person or in a group. **2 and 4 are the whole conversation.**
- It arrives as `chat.delete`: `attach.type` is 0 for "only me" and 1 for everyone, and
  `attach.contents` lists `type`, `uidFrom`, `uidTo`, `clientDelMsgId`, `globalDelMsgId`.

**Reply** (`oxv.B3`): the text body with one property more, tag 2: author's ID (i32), client ID,
global ID and time (i64 each), message type (u16), the quoted text and its attachment JSON (each a
u16 length and bytes), time to live (i64). It arrives as an ordinary message with `quote`:
`ownerId`, `fromD`, `cliMsgId`, `globalMsgId`, `cliMsgType`, `ts`, `msg`, `attach`, `ttl`.

- The command is 113 for a person and **207 for every message to a group**, with or without
  properties (`oxv.C2`, which jadx only gives as bytecode: `-m fallback`). `C2` always calls `B3`, so
  the group body starts with the sub-command and the number of properties too. The rest of the header
  is that of a text: message type 2, asking for a receipt, recipient type 3 or 4, sub-command 1 in a
  group. Both reference clients agree about 207. zrust keeps 201, which works, for a
  group text without a quote.
- The quoted text is not encrypted with `CrypKey`, also when the text of the reply is (`B3`), and it
  is not decrypted when it arrives (`ga20.c` changes only `msg`).
- The type is the number from `szg.g`; quoted text is always 1, also if it was sent as 41 (`t8m.a`).
- For anything but text the APK puts the attachment JSON, with addresses, in the quote. zrust leaves
  it empty: `m920.j` then still names the kind, and `ChatRow` looks the original up by its ID.
  What Zalo on a computer or an iPhone shows then is unknown.
- `partialQuote` (`pos`, `len`) marks a part of the text. zrust ignores it.

**Reactions** (`oxv.E2`, `szg.x0`): command 1780 for a person, 1785 for a group, message type 2,
asking for a receipt, sub-command 0, with a new client ID in the header. The body is the message type 55
(u16), a zero byte, six zero u16, then a u16 length and JSON: `rType`, `rIcon`, `msgSender` (the author of
the message, as text), `rMsg: [{cMsgID, gMsgID, msgType}]`, `source`. `rType` -1 takes back that
`rIcon`, or all of the user's reactions if it is empty.

- The first six (`hml`): `/-strong` 3, `/-heart` 5, `:>` 0, `:o` 32, `:-((` 2, `:-h` 20. ZolaKit
  has `:-o` for the fourth. Any other emoji is its own `rIcon`; zrust shows those but does not send them.
- `source` is the place in the app where the user tapped, and `insight` inside `rMsg` also only
  describes the tap. The APK's own body for taking back (`szg.i`) has neither, and its reader
  takes a missing `source` as 0, so zrust leaves both out. Whether the server accepts a new
  reaction without `source` is unproven.
- The APK counts every tap, so one person can give several of the same. zrust counts people.

ZolaKit sends reactions to a person as command 113, sub-command 55, instead. They arrive with the
same JSON as text in `attach.params`: commands 1780 and 1785, and 1782 and 1787 for missed ones.
`fromU` is who reacted. With `hasMore` or 50 items the APK asks for the next page with the same command
and sub-command, the last ID (i64) and 50 (`s1p.P0`). It also confirms each reaction with 1781 or
1786; zrust does not, as it sends no receipts, so it expects Zalo to repeat them. The type `chat.reaction`
exists in the ordinary lists too. Whether `femc`, `mfetch` and `preload` return old reactions is unknown.

**What zrust does with them.** A recall counts only if `srcId` is its sender and the saved
message is, like the recall, the user's own or not; saved messages do not say who sent them, so in a
group another member's recall is trusted to be their own. The message loses its text and picture and
stays as "Message recalled", or goes without a trace if `deleteMsg` is 1. A deletion of one
message removes it: for "only me" the sender must be the user, for everyone it must be the author
or, in a group, anyone. `messages.json` keeps the IDs (`recalled`), so the original cannot come back
from a later load or a backup. The deletion of a whole conversation is ignored and its shape logged
once. Reactions are kept by message in `messages.json`, with the ID of who reacted, which never reaches an
event or a log. One that was taken back stays there as such, because Zalo can repeat the older one; the
time decides. zrust's own counts as sent only by the rule for messages (type 4, code 0, same sequence
number). A recall or deletion clears them. A reply shows the quoted author and up to 100 characters of `msg`, or only
the kind; the address in `attach` is not kept. A recall or deletion also clears the text in quotes
of that message. A reply needs both IDs and, in a group, the author's, so `messages.json` keeps that ID
(`sender_id`).

### Stickers (read from the APK, 2026-12-31)

Nothing here has been tried against Zalo yet. `sticker_packs`, `sticker_pack` and
`send_sticker` in `src/app_core.rs` use it. They expect
the answer to a request to be message type 3 or 4 with the same sequence number.

Sending uses the chat socket, like text. The fields are the sticker ID (i32), the
pack ID (i32), the type (one byte) and the length of a JSON text (i32), all
little-endian. The JSON holds usage tracking, and size data for one other kind of
sticker; zrust sends length 0.

- One-to-one, from `oxv.B3` and `szg.g` in the APK, and the same in ZolaKit:
  command 113, sub-command 36, with the same prefix as text (sub-command u16,
  property count). The APK encrypts the fields only in end-to-end encrypted chats,
  never with `CrypKey`.
- Group, from ZolaKit only: command 201, sub-command 36, without the prefix.
- My Cloud, from ZolaKit only: the same as one-to-one.
- What counts as sent, from ZolaKit only: the same answer as for text.

The user's packs also come over the chat socket. The requests and field names are
from the APK only:

- Command 1411 (`iep.H`): `1`, then the client version (i32). `stickerCates` holds
  the pack IDs in the user's order; 0 is the built-in pack. The APK treats error
  252 separately and, when the version in it is 0, uploads its own list with
  command 1412. That probably means Zalo has no list yet. zrust then shows only the
  built-in pack. Never send 1412: it changes the account's packs.
- Command 172, sub-command 4 (`oxv.C0`): pack ID, a reason and a position, all i32.
  `list` holds `id`, `type`, `cateId` and `thumbUrl`. When the APK adds a pack it
  sends the number of packs plus one as the position, so another position than -1
  may add the pack to the account. zrust sends reason 12 and position -1, as
  `m22` in the APK does when it only needs the stickers, and only for packs the
  user already has.
- Command 175 (`oxv.B0`): pack ID (i32). `cate` holds the pack's `name`.
- The built-in pack is never requested: `iep.M` has stickers 1 to 30, type 2.

Pictures use the same addresses as received stickers. The APK adds the session key
to its sticker addresses; zrust does not. Recent stickers seem to stay on the phone:
no request for them was found.

### Muted conversations (read from the APK, 2026-12-31)

Nothing here has been tried against Zalo yet. `run_live` in `src/app_core.rs` uses it.

- Command 620 over the chat socket (`nqd.p`, called through `orh` and `goq`): `1`, then
  the client version (i32) and a reason (u16), little-endian. The reason (`hoq`) is 1 for
  the regular check, at most once per `expiredDuration`, and 2 for the settings screen.
  zrust sends 1. What Zalo does with the reason is not known.
- The answer (`orh.a`) has `data.group[]` and `data.chat[]` with `id`, `start_time`,
  `duration`, `mention` and `reminder`, and `data.expiredDuration`, all times in seconds.
  A group's `id` is the bare number. The APK allows either list to be missing; zrust
  treats an answer with neither as unreadable.
- A negative `duration` has no end (`ol20.c`). Otherwise the mute ends at `start_time`
  plus `duration` (`ol20.b`), on Zalo's clock. zrust compares with the phone's clock.
- `mention` (2 me, 3 me and all, 4 all) and `reminder` (2 on) are exceptions that still
  notify (`pth.a`, `vrh.d`). zrust ignores them, so a muted group is silent.
- After reading, the APK starts another step with the entries it calls invalid (`foq`,
  `kek`, `nrh`). That step could not be decompiled; it probably clears them at Zalo.
  zrust sends nothing after the answer.
- Zalo also pushes a change made on another device (`xej.E`: `conversationType`,
  `userId`, `action`, `startTimeServer`, `duration`). Its command number was not found,
  so zrust learns of a change with the next connection.
- ZolaKit reads mutes over HTTP instead (`api/social/profile/getmute`), with the web
  session. The APK does not have that address.

### Read state and receipts (read from the APK, 2026-12-31)

zrust sends none of this, also no answer to a push. It only reads commands 135 and 109 to clear its
own unread marks (`parse_reads` in `src/mobile.rs`), and nothing here has been tried against Zalo. The requests and field names are from the APK. What Zalo's server does with them is
a guess wherever it says so. All of it goes over the chat socket, as JSON unless noted.

**No separate "I read this" request for the user's own devices was found** in the APK's Java code.
All it sends when a conversation is read is the "seen" receipt, and "Mark as read" in the conversation
list (`c2g`) sends that same receipt. So the badge on a computer is most likely cleared by Zalo's
server because of the receipt, and clearing it without sending "seen" was not found to be possible.

What the APK sends (`zmw.e`; message type 1, need-ack 1, no recipient in the header):

| Meaning | One-to-one | Group | `seen` |
|---|---|---|---|
| Delivered | 102, sub 3 | 202, sub 3 | 0, or 1 when that chat is open on the screen |
| Seen | 107, sub 3 | 203, sub 4 | 1 |

- The body is `{"seen":…,"data":[…]}`. Each entry has `cmi` and `gmi` (client and global message
  ID), `si` (sender), `di` (the user, or the group), `mt` (message type number), `st`, `cmd`, `at`
  and `ts`, and sometimes `rGmi`, `fromDI`, `retry`, `err` and end-to-end encryption fields.
- So a delivered receipt can also say "seen". ZolaKit sends "seen" only that way (102 or 202 with
  `seen` 1). Anything that must not reveal reading has to send 0.
- One-to-one, the APK confirms only the newest received message, when the end of the chat is
  visible. In a group it confirms each message that was shown. It waits 2 seconds and sends at most
  50 entries at a time (`g1o`, "SendSeenManager"), and repeats a failed request after 5 seconds.
- Receipts from other people arrive as 102, 104, 107 and 1996, or 202, 203, 208, 209, 212 and 213 for
  groups: `data[]` with `di`, `seen` and `msg[]` (`sid` is who read it, `cmi`, `gmi`). The APK
  answers them with 103, 108, 210 or 211.
- My Cloud: no special case was found. Its messages are the user's own, and "seen" is only sent for
  received ones, so probably nothing is sent. How its badge is synced was not found.

A read on another device arrives as a push with message type 1:

- Command 135 (`rh4.k`, called "SeenOfflineFromPC"; its branch in `h30` was read from the bytecode):
  `type` (1 one-to-one, 2 group, 3 tabs and boxes of the list), `seens[]` with `id` (user or bare
  group ID) and `msgId` (global ID of the last message read), and `evict`. The APK clears the unread
  count when the newest message it holds is not newer than `msgId`, lowers it otherwise, drops the
  notification, and marks the conversation so that it sends no "seen" for it later.
- The APK then answers with command 136, sub 1: `type` (u16), the count (i32), then `id` (i32) and
  `msgId` (i64) of each, little-endian. It names no other person, so it should reveal nothing to
  them. Without it Zalo may repeat the push.
- Command 109 (`rh4.j`): `userIds[]` and `groupIds[]`, cleared completely. It gets no answer.
- Command 2130 (`zmw.d`) asks for the read position of given conversations; its answer has the 135
  objects in `data[]`. It is behind a server switch that is off by default
  (`unread_msg@enable_pull_last_seen`). The `lastSeenMsgs` that `/api/preload` returns for groups
  may hold the same position; that is only a guess from the name.
- "Mark as unread" is a different, manual flag: 131 sets (byte 1) or clears (byte 0) it, 132 is the
  push, 133 asks for the list and 134 is the answer to 132. Clearing it does not touch the count.

The setting "Show 'Seen' status":

- It belongs to the account: command 271, sub 0, with ID 11 and value 0 or 1 (both u16). It comes back
  among the settings as `display_seen_status` with `id` and `value`. The APK takes it as on when
  it has no value.
- The APK's own text says that when it is off, friends do not see when the user reads, and the user
  does not see when friends read.
- It changes none of the requests above. The APK checks it only to draw its own screens and sends
  107 and 203 either way, so hiding must be done by Zalo's server. Its text speaks of friends and
  does not mention groups, strangers or "delivered".

### Sending photos, videos and files (read from the APK, 2026-12-31)

Tried against Zalo on 2026-12-31, both times with a file under 1 MB to My Cloud. Zalo confirmed both
messages, and both files opened in Zalo on a computer:

| `uploadFeature` | `subCmd` | Upload server | Address in the message (`org`) |
|---|---|---|---|
| 2 (video, as in ZolaKit) | 10 | `video-stal-2001.dlmd.me` | `f2000-zvc.dlmd.me` |
| 11 (file, as in the APK; used now) | 0 | `file-stal-2001.dlfl.vn` | `f2001-zfcloud.zdn.vn` |

That proves the address request, the upload of a file in one piece, the answer (`org`, `fileSize` as
text and `expiredTime`), and the file message to My Cloud, which also comes back with a reload.
Unproven: a file to a person, a file to a group (type 12), photos anywhere (types 0, 9 and 5),
videos, and a file of more than one piece.

Zalo's Android app did not show messages sent from zrust, text included, after it signed in again.
That was seen in a one-to-one chat and in My Cloud. So check a send in Zalo on a computer or with the
recipient, not in Zalo's app on the phone.

`src/media.rs` and `send_media` in `src/app_core.rs` hold the code.

The APK uploads over a second chat-type socket or over HTTP; zrust uses only HTTP. A
photo takes three steps: ask for upload addresses, upload, send the message.

Found in the APK (`libznetwork.so`, `oxv.B3`, `szg.g`, `uo4.j`, `ijs.b`):

- The field names of the address request (`cliFileId`, `uploadFeature`, `subCmd`,
  `destId` and so on), and `listUrls` in its answer.
- The multipart upload: boundary `ZiNgMeMoBiLe`, `chunk_id`, `total_chunk`, `crc`, the
  signed and encrypted `data` parameter, and the header `ApiVer`. The header
  `x-md-hv: f=<version>; v=<checksum>` is in the APK's other upload form, `raw`, which
  zrust does not use.
- The answer's `data`: `org`, `thumb`, `hd`.
- `uploadFeature`, the upload type (`ZaloUploadManager::GetFeatureUpload` and `GetFunctionUpload` in
  `libznetwork.so`, with the command numbers of `sm30.h` and the recipient type of `dz4`):

  | | To a person | To My Cloud | To a group |
  |---|---|---|---|
  | Photo | 0 | 9 | 5 |
  | HD photo | 4 | 10 | 6 |
  | Original photo | 16 | 18 | 17 |
  | Video | 2 | 2 | 2 |
  | HD video | 14 | 14 | 14 |
  | File | 11 | 11 | 12 |

  Only 11 to My Cloud has been tried. Another type may name an upload server on a domain zrust
  refuses; the log then has "Refused the upload address on ...".
- `subCmd` is 0 in the address request (5 when the app uploads while it still writes the file),
  `numOfFiles` is 0 and `httpVer` is 1 unless Zalo's settings say otherwise
  (`GetUrlUploadRequest`).
- The app reads only `org` and `fileSize` from the answer for a file (`ijs.a`, `j84.I2`). It has no
  use for `expiredTime`.
- The one-to-one message: command 113, sub-command 32, the same prefix as text, then
  title, caption, photo address, thumbnail address, number of children (u16), action
  and params. Each text has its length (u16) in front. The APK leaves the action
  empty and puts `width`, `height`, `contentId`, `fileSize` and `is_original` in
  params. It encrypts the fields only in end-to-end encrypted chats.
- The file message (`do4.k`): the same layout with sub-command 46, the file name as the
  title, no thumbnail and an empty action. Params hold `fileSize` (as text), `checksum`,
  `fileExt`, `tWidth`, `tHeight`, `duration`, `fType` (1) and `fdata`. The upload answer
  has the address in `data.org`. The bytes zrust sends match `oxv.B3`. A file to My Cloud is built
  the same way, with 204278670 as the recipient. The code that reads a received file (`do4.m`, `j84`,
  `ChatRowFile`) needs no field that zrust leaves out, and My Cloud's file tab takes every message of
  the file type (`fm1`).
- The video message (`tp4.k`): the photo layout with sub-command 44 and an empty title.
  Params hold `duration` (milliseconds, cut to whole seconds), `video_width`,
  `video_height`, the same two as `video_original_...`, `video_rotation`, `fileSize` and
  `isHD`. The upload answer has the address in `data.org`.

From ZolaKit, and accepted by Zalo in both tries:

- The address `https://photo.talk.zing.vn/api/v1/video/upload-config` and its
  `session_key` header. The APK gets the address from its settings (`uploadConfig`)
  and names that host only for stories.
- The names inside `data`, `crc` as the CRC32 of the piece, and `x-md-hv` with version 1 and the
  CRC32 of the whole file.
- `checksum` as the MD5 of the file. Whether Zalo compares any of these checksums is not known.
- The message to My Cloud: the same as one-to-one.

From ZolaKit only, so unproven for an Android session:

- Pieces of 2 MB numbered from 1, when there is more than one.
- The group message: command 201 without the prefix.
- A video's poster is uploaded first as an ordinary photo, and its address is the thumbnail
  of the video message. The size is the upright one, with rotation 0.
- What counts as sent: the same answer as for text.

ZolaKit sends the action `chat.photo`, `chat.video.msg` or `share.file`, and other params
(`url`, `thumb` and `fileExt` for a photo, `fileName` for a file, `clientFileId` for a
video). If Zalo refuses the message, try those next.

Zalo's own app sends a standard photo at up to 1280 px and 1 MB, and an HD photo at up to
2048 px and 10 MB. It removes the place and date from photos by default. zrust makes a
new JPEG from the pixels, so no EXIF goes along. Videos and files go unchanged, and at most 100 MB;
Zalo's own app allows 1 GB for a file and 100 MB for a video, which it may compress first.

### Receiving files and videos (read from the APK, 2026-12-31)

Unproven: zrust has not downloaded a file or video yet. Seen live is only that the user's own file in
My Cloud comes back with a reload as `share.file`, with its address in `attach.href` and a `checksum`
of 32 characters in the params.

What the message carries. The type is `share.file` (22) or `chat.video.msg` (19), and `attach` holds
the same object in one-to-one chats, groups and My Cloud (`j84`, `vn4`); `params` is JSON text in it.

| | File (`do4.m`) | Video (`tp4.o`) |
|---|---|---|
| Address | `href` | `href` |
| Name | `title` | none |
| Preview picture | `thumb`, often empty | `thumb` |
| Size in bytes | `params.fileSize`, as text | `params.fileSize` |
| Checksum | `params.checksum` | none |
| Other params | `fileExt`, `fType` (2 is a folder), `fdata`, `tWidth`, `tHeight`, `duration` | `duration` (ms), `video_width`, `video_height`, `video_rotation`, `isHD` |

- The sender writes all of these, so none can be trusted, the checksum included: it shows a broken
  download, not a safe file.
- There is no expiry in the message. The app works it out from the message's age: 14 days, or 7 for a
  file over 100 MB, unless Zalo's settings say otherwise (`cg4.j`). It shows no such date in My Cloud. An
  HTTP 404 is what it reports as expired (`i58`, `j84.w6`).
- There is no key, and the app saves a file as it arrives (`k58`). End-to-end encrypted chats encrypt
  the text of `attach`, which zrust cannot read.
- `fileUrlToRenew` and `thumbUrlToRenew` are the app's own notes for forwarding a file (`bno`), not
  something the sender's message needs.

How the app downloads a file (`j84.y6`, `n58`, `k58`, `i58`):

- A plain `GET` of `href`, following redirects. It adds no session key, cookie or signature. To an https
  address it adds `viewerkey` (a value from Zalo's settings), `zcid`, `platform`, `clientVersion`,
  `networktype` and `operator` (`h4d.b`), to any host. Whether the servers need one of them is not known;
  zrust's pictures load without any.
- It checks no host. Its settings can swap a host for another one (`b28`), and an automatic download can
  put `a-` in front of the host. zrust needs neither.
- If the message has a checksum, it compares the MD5 of the file with it and deletes a file that differs.
- The app's video player fetches videos in native code (`k88`), which was not read.

zrust sends only `Accept` and `Host`, and checks the host of the address and of every redirect. Whether
Zalo's servers answer such a request has not been tried.

The hosts of other people's files are not known. The user's own files were on
`f2001-zfcloud.zdn.vn` and, when uploaded as a video, on `f2000-zvc.dlmd.me`, so videos from other
people are probably on `*.dlmd.me`. ZolaKit names `*.dlmd.me` for voice messages too.

### Friends list and the first message to a friend (read from the APK, 2026-12-31)

The request worked on a real account (2027-01-01): the answer had `count` and the fields below, and the
pictures loaded. The first message is untried. zrust sends the request to `friend.api.zaloapp.com` only, at most
once a day by itself or when the user asks, and `parse_friends` reads `userId`, `displayName` and `avatar`. The log line
`Friends answer:` tells the number of friends and the fields of the first one, without values.

The request (`oxv.G1`, called by `alw.f`):

- `GET /api/friend/loginfriend` with `avatarSize` 160, `actiontime` 1 and `isSorted` 1. There is no
  page, count or "changed since" field: one answer holds every friend.
- The server address built into the APK is `https://friend.talk.zing.vn`, but the app prefers one from
  its `service_map` table. ZolaKit takes `https://friend.api.zaloapp.com` from the iOS app and sends
  the same request there, with `avtSize` and `type` added. That host passes `is_zalo_url`; the other
  does not, so it must not get the session key.
- ZolaKit encrypts the request like zrust's other chat requests and decrypts the answer with `zcid`.
  `data` is the array itself in the APK; ZolaKit also accepts it under `friends`.
- The app asks at most once a day. Every eighth time it loads the whole list this way. The other times
  it asks the socket for the IDs only (command 392, sub-command 1, no body), then for the profiles it
  lacks (394, sub-command 1). zrust does not need these.

What an entry carries (`alw.z`, and `alw.A` for command 394):

| Field | What it is | Personal beyond name and picture |
| --- | --- | --- |
| `userId` | account ID, the same as in chats | no |
| `displayName` | name | no |
| `avatar`, `avt_version` | picture address | no |
| `phoneNumber` | phone number; the app counts how many entries have one | **yes, never leaves the parser** |
| `username`, `uname` | user name; it can be a phone number, as in profiles | **yes, treat as a phone number** |
| `lastActionTime`, `isActive` | when they were last active | **yes** |
| `dob`, `sdob` | birthday | **yes** |
| `gender` | gender | **yes** |
| `globalId` | another ID of the account | **yes** |
| `lastUpdateTime`, `profile_stt` | time of the last change, a state; the app can leave out friends with state 2, meaning not known | not needed |
| `account_type`, `business_account`, `zstyle` | business details, profile decoration | not needed |

`isFr` and `isValid` are only checked in the answer to 394. A `displayName` could also be a phone number.

The first message:

- The user ID is enough, as far as the code shows. The header of command 113 holds the recipient's ID,
  and the body (`oxv.B3`) has no field for a new conversation. ZolaKit builds a first message the same
  way. No command that creates a one-to-one conversation was found. The code that calls `B3` was not
  readable, so this is not proven.
- The app has a friend check (command 378), but the callers seen are on other screens, such as inviting
  people to a group.
- It shows a warning above an empty chat with someone who is not a friend, and has texts about a limit
  on replies to strangers. A friend who has removed the user may count as one. The error code for a
  refused message is not known.

What it reveals:

- To Zalo: that this session loaded its friend list, which the official app does by itself. The request
  names no friend. `actiontime` 1 probably asks for the times of last activity; whether Zalo accepts the
  request without it is not known.
- To friends: nothing was found that would tell them. The request has no field for being online or for
  viewing a profile.
- Do not ask for a profile per friend to fill the list. The app's own profile request (command 151)
  carries where the profile was opened from. The list already has the names and pictures.
- A picture loads from Zalo's picture servers, which then see which one was asked for, as with chats.

### Backup of the official app (read from the APK, 2026-12-31)

A restore of a real backup worked on the phone (`encrypted_version` 1, `encrypt_type` 4, no hidden
chats): info, key request, download, decryption and reading. Still unproven: a 6-digit PIN, a
64-character code, the wrong-code answers, a backup with hidden chats, and a Google-protected one.

- `GET bkmsg-talk.zaloapp.com/api/msgbackup/info` answers `{cross, other, server_time}`.
  The APK restores `cross` (`c21`). Its `db_info` is a JSON string. `/api/msgbackup/remove`
  deletes the backup; never call it.
- `encrypted_version` 1 means a random AES-256 key that Zalo keeps, locked with the user's data
  access code. The protection key is PBKDF2-HMAC-SHA256 of the code, salt
  `md5hex(uid) + "_5b!B*2AX@"`, 10000 rounds (`l430.a`). Older backups (version 0) are not supported.
- `encrypt_type`: 2 is a 6-digit PIN and 3 a 64-character code. With 4 the user has no code: the
  APK makes it from the account ID and a fixed text (`mtz.a`). With 6 a random code is kept in the
  user's Google Drive; zrust cannot read that. The login response names the type in
  `user_data_protection.encryption_type`.
- `POST zcld.chat.zalo.me/cloudmedia/keys/basic/v1/fetch-key` (`plus` for zCloud subscribers) has
  one multipart field, `data`, with the SHA-256 of the protection key. `encrypted_secret_key` is
  AES-256-GCM as ciphertext, 12-byte nonce, tag (`br20.f`). Errors: -209 no key, -210 wrong code
  (`attempt_left`), -212 too many tries.
- The file is AES-256-CBC with a zero IV that starts again every 64 KiB (`CipherStrategy.cpp` in
  `libzalosqlite.so`): `ZDB4.0` or `ZDB4.1`, a file list, then one xz stream with a SQLite database per conversation (`ChatContent`). `TimeStamp` is stored as text.
- `hidden_chat` is AES-256-GCM with the same key and the nonce first, then gzip, then JSON (`pyz.h`).
- Attachment data seems to be in the `BinNet` column, which is not decoded yet.

### Cards of official accounts (read from the APK, 2027-01-01)

Not tried with a real message. The kind is `text.type` or `msgType`, and the content is an object, a list or its JSON text.

- `chat.list.action` (15): a list. Each entry has `title`, `description`, `thumb`, `href`, `action`, `type` and `params` (JSON text). `type` is `l.a.header.only` or `l.a.header.full` for the header. `params` can have `data` for the action, and `customTitle` and `customDesc`, which replace the title and the description.
- `chat.recommended` (12): one object with the same fields. Its `action` tells what it is, spelled like this: `recommened.link` for a shared link; `.user` and `.vip` for a contact, whose `description` can hold a phone number; `.misscall`, `.calltime` and `.groupcall` for calls, which zrust shows by name only (that the sender is the caller is inferred); `.stickerset`, `.game`.
- `chat.webcontent` (24) and `chat.webcontent.v2` (53): a layout that Zalo's own engine ZInstant draws, from data in the message or from an address (`zinstantdata`). `params.customMsg` is the text that Zalo's app shows in the list of conversations, and zrust shows only that.
- `customMsg`, `customTitle` and `customDesc` are `{"msg": {"vi", "en", "my"}, "highLightsV2": [{"uid", "dpn", "type", "ts"}]}`. The names in `dpn` go in place of `%1$s` and so on.
- Buttons are in `footerv2` of the message, whatever its kind: `{"type": 0, "data": {"footerList": [{"type", "title", "buttonTitle", "actionType", "actionData", "startTime", "endTime"}]}}`.

What the actions do in Zalo's app:

- `action.open.inapp` and `action.open.outapp`: open an address, which is the data itself or its `url`.
- `action.query.show`: sends the data as an ordinary text of the user. `action.query.hide` sends it without showing it, and the `.v2` ones use another request; neither was followed further.
- `action.open.phone` and `action.open.sms`: `{"phoneCode", "content"}`. There are several hundred more, most of them for screens of Zalo's app.

### Voice calls (read from the APK, 2026-12-31; outgoing calls tried 2027-01-01)

Two outgoing calls were made from a real account to Zalo's app, without sound: one cancelled while it
rang, one answered and then ended. Proven by them:

- Zalo accepts the short 401, 416, 408, 405 and 409 that zrust sends (code 0), and a call ID from the
  phone's clock. The pushes came in the order 415, 407, 403.
- The relay let the phone in at the first try, with 0 in the recording byte.
- Both calls had protocol 3, `srtpMode` 1, no `srtpNoSeq`, a key in `srtpKey`, no key for each direction,
  and `securePolicy` not `required`. The other app agreed to that mode and to Opus at 16 kHz.
- The answered call stayed connected for the 4 seconds it lasted.

Later calls with sound, the same day:

- One lasted 36 seconds. zrust sent about 49 packets a second and got about 48, all of them readable Opus of
  320 samples; none was refused, and none was RTCP or zrust's own. Both people heard each other clearly.
- 403 with status 3 came when the other person declined. 407 came between 0.4 and 4 seconds after 415, and
  once not within 17 seconds.

An incoming call worked the same day, for a few seconds; longer calls are untried. In the rest of this section, "Read" means it was followed in the
code of version 261202911 (jadx output, and the disassembly of `libzrtc.so`, which has symbols).

The desktop calls in `vendor/zalo-proto` use HTTP (`/api/voicecall/*`). The phone app does not: every
step goes over the chat socket, and the sound over UDP to a relay of Zalo.

Commands (read: `frt`, `uot`, `brt`, `d6e`, `nr30`). The header names no recipient, as in
`ChatSocket::request(None, ..)`. All numbers are little-endian, and a text is a `u16` length and UTF-8.

| Command | Sent as | Body |
| --- | --- | --- |
| 401, sub 4 | caller asks for a relay | `u8` 1 for audio, `u8` 4, `i32` callee, `i32` call, codecs, `i32` 0, text "", text with a cache of native settings (may be empty) |
| 416, sub 2 | caller, once the relay let it in | `i32` callee, `i32` call, codecs, RTP address, RTCP address, session, "", "", terms, `i32` 0 |
| 402, sub 3 | callee answers | `i32` caller, `u8` status, `i32` call, session, RTP address, "", codecs, terms |
| 405 | caller cancels | `i32` callee, `i32` call, `i32` type, `i32` 0 for audio |
| 407 | callee's phone rings | `i32` caller, `i32` call, `i32` 0, `i32` opened from a notification, text |
| 408 | caller confirms the answer | `i32` callee, `i32` call, `i32` 0 |
| 409 | either ends the call | `i32` other person, `u8` 0, `i32` call, session, RTP address, "", `i32` reason |

- The call ID is Zalo's time in milliseconds, cut to 31 bits (`jpt.v`).
- Outgoing: 401, its answer, relay sign-in, 416, push 415 or 407, push 403, 408. Incoming: push 402,
  relay sign-in, 407, 402 when the user accepts, push 408. The body of a push is JSON under `data`,
  the header names its sender, and the app ignores one whose sender and `id` do not both match.
- Any other `status` in the answer to 401 refuses the call. For 1, 5 to 7, 9, 11, 12, 14 and 15 the app shows
  Zalo's own text in `msg`, and for 2 that the person is not online. Status 1 was seen on a real account
  (2027-01-01) for a call to an official account, which Zalo does not allow; its text was not kept.
- The answer to 401 has `status` (0, 3 and 4 go on), `protocol` (must be 3), `sessId`, `servers`,
  `zrtc_config`, `timeoutNotRingring` (default 20 s) and `timeoutRinging` (default 35 s).
- Status in 402 and 403: 0 accepted, 1 busy (read, `uot.s2`), 3 declined, 5 the callee's relay sign-in
  failed. That 6 is no answer is inferred from the sounds and texts that follow.
- A second call during a call gets 402 with status 1, no codecs, and `{"reason": 3}` as the terms; 4 when it
  is from the same person, 2 for a caller who tries to resume a call, and 1 during a call of the phone's
  own. When two people call each other at once, the app compares the call IDs and connects them; zrust
  answers busy.
- A push of a call is dropped without an answer when the same sender and `id` came before, or when it is
  too old (`jpt.m`): Zalo's time minus `ts` is more than `checkExpire`, both in milliseconds. Without
  `checkExpire` the app takes it at any age. Which values Zalo sends is not known.
- Zalo's time (`l5r`) is the phone's clock corrected by a time from the server. zrust keeps no such
  correction.
- Type in 405 (`uot.y`): before the other phone was reached, 5 when the user cancels and 6 after the
  time limit; after that, 4 and 2. The app sends no 405 before 416.
- Codecs are a JSON list. zrust offers `opus/16000/1`, payload 112, 20 ms (320 samples, 20 kbit/s).
- The terms (`extendData`) are JSON. Read: `callType` (1 is video), `srtpMode`, `srtpDirectionalKey`,
  `srtcp`, `sP2P`. The app sends about twenty more, and which of them Zalo or the other app needs is
  not known.

Relay (read: `ZRTPPacket`, `ZRTPConnector`; not the ZRTP of RFC 6189):

- A control packet has a header of 21 bytes: `u8` 1 request or 2 response, `u8` version 1, `u32` 0,
  `u32` sequence, `u32` own user ID, `u32` token, `u16` command, `u8` sub-command.
- Sign-in is command 11 for the caller and 12 for the callee, token 0, sub-command 1: `u32` call,
  `u32` other person, session, and five bytes with their length in front. It goes to every server once a
  second. The answer is `i32` code, and with code 0 `u32` call, `u32` token and a text.
- The five bytes: `u16` 2, `serverRTCP`, a ping level, and a byte set from **`enableVoiceRecord`** in
  Zalo's settings (1, or 2 with a key for each direction). It looks like Zalo telling the relay to
  record the call; what the relay does with it is not known. zrust always sends 0.
- Command 3, sub-command 0, with the token and `u32` call, leaves the relay.
- Sound goes out as `u8` 3, `u32` token, SRTP, and comes in as `u8` 4, SRTP.
- An entry of `servers` has `rtp` or `rtpaddr`, and `rtcp` or `rtcpaddr`, each `ip:port`.
- Push 402 has no `servers` (seen on a real account, 2027-01-01), only `rtpIP`, `rtcpIP` and `rtpSerIp`. The
  app checks only that the first two are not empty (`uot`) and gives them to its native library. Whether that
  or Zalo's server checks them further is not known.
- Command 2 is a ping. Both callers found (`Peer::onResetSocket`, `updateAddressSocketWithCurServer`) send
  it after the socket or its server changed. zrust keeps one socket and sends none. `pingInterval` in the
  answer to 401 is stored by the app (`uot.M`), and no code was found that reads it.

Encryption (read: `parseCallConfig`, `_parseExtendData`, `Peer::createAndInitSRTP`):

- The sound is SRTP with a key from `zrtc_config.srtpKey` in the answer to 401 and in push 402. When
  it is empty, the key is the first 30 characters of the session ID. **Zalo hands out the key, so a
  call is not end-to-end encrypted**: Zalo could listen, as could whoever gets that JSON.
- `srtpMode`: 1 and 2 are AES-CM with an HMAC-SHA1 tag of 80 and 32 bits, 3 has no tag, 7 and 8 are
  AES-GCM. Anything else, and two sides that do not name the same mode, means **no encryption**, and the
  app goes on unless `securePolicy` is `required`.
- With `srtpDirectionalKey` on both sides, each direction has its own key: HKDF-Expand with SHA-1 and the
  labels `zrtc-srtp-client-aud` (the caller sends) and `zrtc-srtp-server-aud`.
- With `srtpNoSeq` the app sets the packet number to 0 before it encrypts, so every packet of a
  sender gets the same keystream. Two packets are then enough to learn about the sound.
- Not known: whether Zalo ever chooses another mode, or leaves the key empty.

Direct connections: the app can leave the relay (`sP2P`, `p2p` in the terms, command 432, ICE), and each
side then sees the other's IP address. A side that sends no candidates cannot be reached that way, as
far as the code shows. The address of the relay in 416 is written by the caller. A changed app could
name its own computer there and learn the callee's IP address before the callee answers.

Not needed for a call, and only reports to Zalo: 406 (call statistics) and 420 (rating).

Sound (read: `AudioRtpRtcp`, `AudioDevice`, `Peer`, `CallController` in `libzrtc.so`):

- The clock of the RTP time is 16000, not the 48000 of RFC 7587: the encoder counts in its own sample
  rate, and `sendAudioData` compares the clock of the payload with 16000 for one channel.
- The app adds a header extension with a transport sequence number (type and ID 5) only with its newer
  congestion control, and a second one (13) in one mode. It reads packets without them. zrust sends none
  and skips those that arrive.
- RTCP goes out as `u8` 5 and `u32` token (`Peer::onSendAudioRtcp`), not among the sound. It feeds the
  statistics and the bit rate; no code was found that ends a call without it. zrust sends none and drops
  what comes.
- When muted, the app encodes a buffer of zeros in place of the microphone's, so packets go on.
- `_isShouldAutoHangup` counts how often in a row neither sound nor video came in, and ends the call at a
  limit, `autoHangupTime`. That is why a muted phone must go on sending. The limit is 30 (`ZRtcConfig::init`),
  unless `zrtc_config` has another. The unit seems to be a second: the Java side multiplies the count by
  1000 (`uot`). After 5 (`badConnectionTime`) the app only shows a bad connection. zrust always
  ends after 30 seconds and does not read Zalo's own value. Which value Zalo sends is not known.
- The app limits the delay of its sound to 200 ms (`JITTER_AUDIO_DELAY_MAX_MS`), and so does zrust.
- Packets can hold more than 20 ms, because the app can change that during a call. zrust reads up to 120.

Not known:

- Whether a relay drops a phone after some time.
- Whether a relay that refuses a sign-in would accept a later one. zrust does not ask it again.

### Video calls (read from the APK, 2027-01-01)

Nothing here has been tried. "Read" means it was followed in the code of version 261202911 (jadx output, and
the disassembly of `libzrtc.so`); what is only concluded from it is called inferred. The commands, the
relay and the encryption are those of a voice call above, and only the differences are listed.

Commands (read: `d6e`, `frt`, `uot`, `nr30`, `hot`, `CallController::getExtendData`):

| Command | Difference for video |
| --- | --- |
| 401 | the first `u8` is 3 instead of 1; the sub-command stays 4 |
| 416 | sub-command 3 instead of 2; `callType` 1 in the terms |
| 402, 407, 408, 409 | none in the fields; the terms in 402 say `callType` 1 |
| 405 | the last `i32` is 1 instead of 0 |
| 412 | asks to turn a running voice call into video: `i32` other person, `i32` call, `i32` 0 |
| 421 | tells the state of the camera: `i32` other person, `i32` call, `i32` state, text, `i32` reason |

- An incoming call is a video call only by `callType` 1 in the `extendData` of push 402 (`nr30.R`).
- `video.enable` in the answer to 401 and in push 402 says whether video is supported in this call. The app
  hands it to `zrtc_call_config_set_support_video_call`; what a call without it does is not known.
- The terms add `video: {"codec": [...]}` with exactly one entry, `h264`, payload 97 (`_getVideoCodecSupport`).
  The packets use 100 all the same. Others that matter for video: `packetMode`, `supportHevcDecode` and
  `negoVidQual`. No field for resolution or bit rate was found in the commands.
- 412 (`uot.k2`, `frt.switchToVideoCall`): the asking phone waits 30 seconds, the asked one shows a question for
  60. Yes is 421 with state 1 and reason 10, no is state 0, reason 11 and the text
  `{"reason":"RejectSwitchVideo"}`. A 412 in a call that has video already is answered with 421 and reason
  13. `enableA2V` in push 402 and in the answer to 401 seems to allow the switch.
- State in 421: 0 off, 1 on, 2 stopped by the app itself. Reasons: 0 off by hand, 2 the app went to the
  background, 3 screen off, 4 camera frozen, 7 on by hand, 8 back from the background, 15 no permission.
- The app tells the camera state on the relay as well (`vidSendSignalOffCamera`): control command 32, sub-command
  7 on, 8 off, 9 stopped by itself, with an `i32` reason. 17 tells that sending is suspended, 18 and 19
  that the front or the back camera is used; the receiver only logs those two. How the text around it is
  laid out was not read to the end.
- Rotation is not told at all. `VideoSource::OnByteBufferFrameCaptured` turns the picture upright before it is
  encoded, and no rotation header extension is registered. A turned phone then sends another width and
  height in a new SPS (inferred).

Relay and encryption (read: `ZRTPPacket::initZRTPPacketVideo`, `_parsePacketInternal`, `createAndInitSRTP`,
`getSRTP`): the same relay, sign-in, token and socket as the sound. The first byte tells them apart:

| | Out | In |
| --- | --- | --- |
| Sound | `u8` 3, `u32` token, SRTP | `u8` 4, SRTP |
| RTCP of the sound | `u8` 5, `u32` token, RTCP | `u8` 5, `u32` token, RTCP |
| Picture | `u8` 13, `u32` token, SRTP | `u8` 14, SRTP |
| RTCP of the picture | `u8` 15, `u32` token, RTCP | `u8` 15, `u32` token, RTCP |

- 16 and 17 are RTCP of the relay itself. Payloads are at most 1400 bytes (`sZrtcMaxPacketSize`).
- The picture has its own SRTP state with the same mode and **the same key as the sound**. Only with
  `srtpDirectionalKey` does it have its own, with the labels `zrtc-srtp-client-vid` and `zrtc-srtp-server-vid`.
- The SSRC is `videoSSRC` of `zrtc_config`, or else the sender's own user ID, and the sound does the same
  with `audioSSRC` (`getVideoSSRC`, `getAudioSSRC`). Without those fields, sound and picture share key and
  SSRC, and so the keystream. zrust must use two different random ones, and must keep one SRTP
  state per kind of packet for what comes in.
- RTCP is encrypted only when both sides have `srtcp` in the terms.
- The clock of the RTP time is 90000 (`RTPPayloadVideoStrategy::GetPayloadTypeFrequency`).

Codec (read: `VCMCodecDataBase::Codec`, `VideoRtpRtcp::_create`, `RtpPacketizerH264`, `RtpDepacketizerH264`,
`MediaCodecVideoEncoder.java`):

- H.264, payload 100. H.265, payload 123, only when the other side has `supportHevcDecode` in its terms;
  without it the app logs an old version and stays with H.264. So a side that leaves it out gets
  H.264. VP8 and VP9 are in the library, but not registered for a call between two people.
- `packetMode` 2 is RFC 6184: single NAL units, STAP-A and FU-A. Mode 1 is Zalo's own and cuts a frame into pieces
  without FU headers. When the two sides name different modes, or one names none, both use 2.
- The hardware encoder puts SPS and PPS in front of every key frame, in the stream. No parameter sets were
  found in the commands. The software encoders were not checked for this.
- The size is that of the SPS and can change during a call. Zalo's settings can carry a table of steps
  (`bwProfiles`). The built-in one (`BandwidthProfileManager::_init`) has a short side of 240 for 30 to 200
  kbit/s at 8 to 10 frames a second, 360 from 300 kbit/s at 15, up to 800 at 24, and 30 frames a second from
  900 to 1500 kbit/s.
- The profile and level come from Zalo's settings (`profileH264`, `levelH264`). Which ones it sends is not known.
- Header extensions 3 (send time), 5 (transport sequence number) and 13 can be present. No code was found that
  refuses packets without them.

Losses and bit rate (read: `RTCPReceiver`, `ModuleRtpRtcpImpl`, `VideoRtpRtcp`, `VideoReceiver::Process`): plain
RTCP, not something of Zalo's own.

- A key frame is asked for with a PLI (RFC 4585) that names the SSRC of the sender; a FIR works too. The
  sender passes it on to its encoder. **No interval for key frames is set by default** (`keyFrameIntervalMs`
  0), so after a lost packet the picture probably stays broken until zrust sends a PLI. The app asks at
  most every 500 ms (`requestKeyFrameRateMs`).
- Lost packets are asked for with a NACK and sent again with the same SSRC and payload type. The app keeps
  the last 600 packets.
- RED (118) and ULPFEC (119) are registered for receiving, but no caller of `VideoRtpRtcp::enableFec` was
  found, so a call between two people seems to go without them. A receiver should still count them.
- The bit rate follows REMB, or transport feedback in the newer congestion control (`gccMode`), and the loss
  in receiver reports. After 3 seconds without any RTCP for the picture, `checkNoReport` halves the bit rate,
  again and again down to the lowest allowed. It does not end the call. One mode of the congestion control
  skips this. So a phone that sends no RTCP probably gets a picture that starts, then gets small and coarse,
  and any RTCP keeps this one check from acting.
- `checkSuspendSendVideo2` can stop the picture when the estimate stays below the lowest rate for 3
  seconds, only with a setting of Zalo's, and tells the other side with sub-command 17.

Receiving alone: `_isShouldAutoHangup` counts only seconds in which neither sound nor picture came, so a
call goes on while sound comes (read). The app has a state for a camera that is off, set by 421 or by
sub-command 8, and then shows that instead of a frozen picture. zrust would have to send it at the start
(inferred).

Must not be sent for a video call:

- What the voice section names: `sP2P`, `p2p`, command 432 and the sub-commands of command 32 for a direct
  connection (2 and 3), 406 and 420, and the recording byte, which stays 0.
- `set_os_info`, `uptime`, `fromNoti`, `platform` and the network type in `negoVidQual` (`NegoNetworkInfo`), which
  tell about the phone. Leaving out `negoVidQual` also ends that exchange, because both sides need it.
- 449 with a picture of the screen (`uot.D1`), the camera filter statistics, and the call log uploads.

Not known, and only a real call can tell:

- Whether the relay passes on packets of kind 13 when 401 or 416 has less than the app sends, and whether
  `video.enable` is on for every account.
- Which `srtcp`, `gccMode`, profile and bit-rate steps Zalo's settings choose today.
- Whether Zalo's app starts its camera at once, or only after it heard that the other camera is on.
- What an iPhone or Zalo on a computer sends. Only the Android app was read.
