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

- Host `cargo test` compiles everything except `src/slint_ui.rs`, which is `cfg(target_os = "android")`. Only the APK build type-checks that file. The chat socket loop, the answers of the real Zalo and the interface need a physical device.
- Tests of `src/app_core.rs` must not reach Zalo: a session without a user ID stops every request before the network.
- The host build's ~11 dead-code warnings are expected: no screen uses those items yet, or only `src/slint_ui.rs` does. Do not delete "unused" items there on the strength of those warnings.
- `analysis/`, `tools/`, `signing/`, `dist/` and `target/` are git-ignored, so a root search skips them. To search the decompiled APK, pass `analysis/` as the path.

## Architecture

- `src/lib.rs`: `android_main` entry point (NativeActivity, no Java/Kotlin code). The Android manifest is generated from `[package.metadata.android]` in `Cargo.toml` by `cargo apk2`.
- `src/store.rs`: platform-neutral private file I/O (mode 0600), used for the mobile advertising ID and `zalo-session.json` in the app's internal data directory.
- `ui/app.slint`: a single `AppWindow`. Screens are switched by the `signed-in`, `show-question` and `show-captcha` properties; `busy`, `error` and `status` drive feedback.
- `src/mobile.rs`: host-testable mobile protocol client. It handles ZAID Android device registration, request signing/encryption, the password cipher, native security questions, H5 friend verification, captcha parsing, response parsing, and the mobile chat REST inbox. Keep crypto/message-parser vectors in its tests.
- `src/socket.rs`: host-testable chat socket (X25519 + AES-256-GCM sign-in, pings, decoded pushed frames). `mobile::parse_pushed_messages` reads the messages in them.
- `src/media.rs`: host-testable photo, video and file sending: what leaves the phone, the upload over HTTP, and the message body.
- `src/times.rs`: host-testable times and day labels, in the phone's own time zone (`chrono::Local`).
- `src/app_core.rs`: host-testable state machine on top of `src/mobile.rs`. It owns the login `Attempt`, the inbox load, and session persistence. Any interface can drive it, so keep Slint and Android types out of it.
- `src/slint_ui.rs`: Android-only Slint side: the window, its callbacks, and turning messages, choices and pictures into models.
- `src/bridge.rs` + `src/events.rs`: the core for the Kotlin interface in `android/`, built only with `--no-default-features --features kotlin-ui` (`.\android\build.ps1` makes `dist\zrust-kotlin.apk` and the made-up-data `dist\zrust-kotlin-test.apk`). `events.rs` is host-tested; the JSON carries names and messages, so never log it. Read `android/README.md` before adding a screen. Slint stays the default build until the Kotlin interface has been tried on a phone. In `android/`, `ChatState.kt` holds the drafts, the sending state and paging: a failed message goes back in front of its own conversation's draft and is never resent, and `chatRows` gives every message its own key, because several can have the ID 0 and two equal keys crash the list.
- `vendor/zalo-proto`: old desktop/web implementation, retained for reference; do not link it. `analysis/` holds the APK decompile and mobile reference material.
- `APK_ANALYSIS.md`: protocol findings behind `src/mobile.rs` (request fields, Zalo error codes, live-login observations). Read it before changing a request or challenge.

### Login flow (`src/app_core.rs`)

UI callback -> `Core::sign_in`, `answer_question` or `answer_captcha` -> `start_attempt(Step)` -> Tokio `RUNTIME` -> `finish_attempt` -> `handle_response` -> `UiEvent` -> `Core::emit` -> `apply_event` on the UI thread. Async code never touches the UI directly; it emits a `UiEvent`.

`Core`'s methods are the commands of any interface. `Core.flags` decides whether a command is refused; the window's `busy`, `sending` and similar properties only mirror it. `on_event` can run with `flags` locked, so it must only post the event to the UI thread.

On every fresh attempt the app registers a ZAID Android device identity. It then sends a `GET` to `/api/register/activeAccountByPassword` with Android app parameters. Zalo can answer with a native security question, an H5 friend-selection challenge, or a captcha bitmap. Challenge state (device profile, question choices, selected answers, `pwd_token`, captcha token/answer, H5 secure URL/session token, verification token) is carried between steps in `Core.attempt`, in memory only.

- `Step` is what the user just submitted; `Attempt.mode` picks the endpoint. A captcha can interrupt any mode, so `Step::Captcha` retries the current mode's request.
- `finish_attempt` works on a clone of `Attempt` and writes it back only when the final request returns a response, so a transport error leaves the previous step's state for a retry. The exception is an accepted H5 answer: its token is saved before `verifyAccount`, and changing the selection discards it (`VerifyAccount` goes back to `H5`).
- A wrong H5 answer comes back as `error_code: -1003` with an empty message. `ask_h5_question` then fetches the question again on the same H5 session and replaces the list.
- Choice pictures (`thumb`/`avatar`) load after the question is shown and are matched to rows by URL. They are optional: a failure must never block sign-in.
- `handle_response` recognises challenges by the fields in the response, not by error code: the same H5 challenge has been seen under different codes.
- The interface passes phone and password again with every step, so do not clear them while a challenge is showing.

The app is a **mobile** client, not desktop/web: `type=2`, `client_type=1`, distributor `GOO`, app version `261202911`. The password cipher uses the APK's AES-128-ECB zero-padding rule, not PKCS#7. The mobile advertising ID is persisted in `mobile-advertising-id`; the completed session is in `zalo-session.json`.

A restored session is only read from disk, not revalidated with Zalo.

### Inbox flow (`src/app_core.rs` + `src/mobile.rs`)

After sign-in or session restore, `load_messages` reads the saved session and calls `mobile::MobileClient` to load the group list, recent one-to-one messages (`femc`), and preload previews. Group names and message sender names become conversation titles; a profile lookup fills unresolved one-to-one titles, and `History.names` keeps the result. Message text with `mcrypt=1` is decrypted with the session's `CrypKey`. The UI gets `UiEvent::Messages` and renders `MessageItem` previews. Each `MessageItem` also carries its thread's messages, so opening a conversation is UI-only state in `ui/app.slint` (`thread-open`, `open-thread`).

The Members button on a group calls `load_members`, which requests `/group/info` with `filterType=3` (members + admins) and merges `admins` with `currentMems`. Its noised reply uses the key `md5(uid + group ID + public key)`; `/group/list` leaves out the group ID. When `setting.lockViewMember` is 1, `parse_group_members` drops ordinary members unless the user is the owner or an admin; keep that filter.

Chat REST uses the mobile session's `session_key` and `zcid`, not the desktop web cookie/session path. The login response does not include `zcid`, so `zcid` is now persisted with `SavedSession` on sign-in; an older saved session gets a generated `zcid` for chat. Do not log session tokens, `CrypKey`, message text, or friend names.

### Live updates (`src/socket.rs` + `keep_live` in `src/app_core.rs`)

`keep_live` holds one chat socket open while `LIVE` says the app is visible (Android `Start`/`Stop`) or stays connected, and is signed in, and reconnects with backoff. A pushed message command only triggers `finish_load_messages`; `UiEvent::Inbox` then replaces the inbox and the open thread. Zalo returns only the latest messages, so `HISTORY` keeps everything loaded so far.

- Zalo allows one socket per session and kicks the older one with command 3. Android can reopen the activity in the same process, so `Core::stop` aborts the `keep_live` task when the UI loop ends; statics such as `LIVE` and `HISTORY` survive.
- `femc` and `preload` leave out ordinary one-to-one messages. `run_live` therefore saves those from the pushed frame itself (`keep_pushed`), and on connect asks for missed ones with command 121 (`request_missed`). Group and My Cloud pushes only trigger the reload, so `note_latest` can still see holes.
- For notifications the Kotlin interface keeps the socket open off screen: `WaitService` in `android/` holds the process and calls `set_stay_connected`. It is off until the user turns it on, because the ping (2/2) may show them as online. Off screen the inbox reloads at most every `HIDDEN_RELOAD_GAP`, and after `LONG_AWAY` the socket is opened anew, because a phone that slept can hold a dead one.
- With `kotlin-ui`, `run_live` asks for the muted conversations once per connection (command 620, untried against Zalo) and keeps them in `Flags::mutes`; `emit_inbox` sets `Conversation.muted` from it. The request only reads; send nothing that changes a mute. A failed answer keeps the last list, or none, so everything notifies.
- Zalo allows one phone app per account: the later sign-in ends the other, in both directions. Only code 102 from `/group/list` may sign the user out (`session_is_over`); a socket refusal, any other code or a network failure only makes zrust ask. That sign-out keeps `messages.json` and sends no log-out request.
- Refresh shows only while `live-down` (from a failed connection until the next one works) or `load-failed` is set. Closing the socket with the screen is not a failure.
- The socket sends no delivered or seen receipts.

### Sending (`Core::send_text` + `run_live` in `src/app_core.rs`)

The UI calls `Core::send_text`, which calls `deliver`: it hands the message and a function that builds its body to `run_live` through `OUTBOX` and waits 20 seconds. Anything else to send goes through `deliver` too. One-to-one text and My Cloud use command 113 with a `CrypKey`-encrypted body, groups use command 201 with plain UTF-8 (`mobile::outgoing_text`).

- Only an answer of message type 4 with code 0 and the same `seq` means sent. Anything else is shown as refused or unconfirmed, and the draft stays; never resend automatically.
- A confirmed one-to-one message is saved with `id` 0, because `femc` does not return it; `add_pushed` fills in the ID by `cli_id` when Zalo sends it back. Group and My Cloud messages come back with the reload instead.
- The open conversation's draft is the `draft` property; the others are in `DRAFTS` in `src/slint_ui.rs`, in memory only. A failed message goes back to the draft of its own conversation. If that one is open, take the focus from the box before changing `draft` (`show_sent`): Slint puts the word being composed at the old cursor, in the middle of the new text.
- The message being sent has a bubble labelled "Sending...". It is not in `HISTORY`, so `Flags::sending_in` adds it again to every `Inbox` and `Older` event. If the message fails, the bubble goes and the text returns to the draft.
- `TextEdit.text` (and `LineEdit.text`) leaves out the word an Android keyboard is still composing. Move the focus away before reading it, as `send()` in `ui/app.slint` does.
- Never send a test message without the user choosing the chat.

### Sending stickers (`sticker_packs`, `sticker_pack`, `send_sticker` in `src/app_core.rs`)

Pack requests go over the chat socket through `ask`; a sticker goes through `deliver` like text. Only the Kotlin interface has a screen for them (`Stickers.kt`), `load_sticker_pack` refuses a pack that was not in Zalo's last list, and nothing has been tried against Zalo; APK_ANALYSIS.md says which parts are unproven.

- Never send command 1412: it replaces the account's pack list.
- Command 172 always has position -1, and only for packs from `sticker_packs`. Another position may add the pack to the account.
- The extra JSON of a sticker is Zalo's usage tracking. Keep its length 0.
- No sticker pictures, pack names or icons in the repository or the APK; they load from Zalo hosts at run time.

### Sending photos, videos and files (`src/media.rs` + `send_media` in `src/app_core.rs`)

`send_media` takes a path, a `SendAs` value, and a chat, reports the uploaded bytes as `UiEvent::UploadProgress`, and returns whether it was accepted; `UiEvent::SendDone` has no error only when Zalo confirmed the message. Text, stickers and media share `start_sending`: one message at a time. Only the Kotlin interface has a screen for it (`Attach.kt`, which copies the picked item to the app's cache and deletes it afterwards), and only a small file to My Cloud has been proven (2026-12-31, opened in Zalo on a computer). Zalo's Android app shows no message sent from zrust after it signs in again, text included, so judge a send by the recipient or by Zalo on a computer; APK_ANALYSIS.md says which parts are unproven.

- The upload carries the session key, so `upload_addresses` accepts only https on Zalo hosts, `photo.talk.zing.vn` and `*.dlmd.me`. Do not add those two to `is_zalo_url`: received pictures must not load from it.
- Send a photo as the JPEG made by `prepare_photo`, never as the user's file, which can hold the place and the date. A file goes unchanged, so the screen must show its name and `media::FILE_NOTE` before it is sent; for a video, `media::VIDEO_NOTE`. The name of a video stays on the phone.
- A failed upload sends no message. The only automatic retry is the next address in Zalo's own list. An unconfirmed message is reported and neither the upload nor the message is repeated.
- Log no file name, address or chat.

### Photos and stickers (`mobile::picture_url` + `picture` in `src/slint_ui.rs`)

`ChatMessage.picture` holds the picture's address. The thread view creates a picture only near the visible area and asks for it through the `picture` callback, which returns it from `PICTURES` or starts loading it and raises `picture-version` when it is there.

- The sender controls the address, so `picture_url` accepts only Zalo hosts. Keep that check: any other server would learn this phone's IP address and when a message is read.
- A failed picture stays failed until the user taps it or the chat socket connects again; both retry every failed picture.
- `open_photo` fetches the photo again at up to 2048 px for the full-screen view, and `PICTURES` keeps only the 640 px one.
- The picture box has a fixed size, so loading does not move the scroll position.
- `MobileClient` follows redirects only to Zalo hosts, for the same reason.
- Files saved before pictures existed have no addresses; `History::refetch_for_pictures` makes paging fetch group and My Cloud messages again.

### Older messages (`src/history.rs` + `load_older` in `src/app_core.rs`)

Near the top of a group or My Cloud thread, the thread view calls `load-older`, which fetches one page (`mfetch` for groups, `femc` for My Cloud) and adds it to `HISTORY`. `HISTORY` is saved as `messages.json` and deleted by "Log out and delete saved messages".

- `History.starts` holds, per conversation, the message ID from which nothing is missing up to the newest. Held messages below it stay hidden until paging reaches them, because time away leaves a hole. Page back from `History::cursor`, not from the oldest held message.
- In `mfetch`, `fGmi`/`fCmi` are the newer end and the optional `tGmi`/`tCmi` the older end. ZolaKit has this reversed; see APK_ANALYSIS.md.
- `History::read` renames a `messages.json` that does not parse to `messages.bad`. If the text could not be read or decrypted, return an error instead, so the good file is not set aside.
- `finish_load_messages` runs on every push, so do not page from it. It saves only when every request succeeded: without the group list, group messages can be filed under their sender.
- Prepending moves the view, so set `older-arrived` when adding older messages; the ScrollView then corrects `content-y`.

### Restoring a backup (`src/backup.rs` + `finish_restore` in `src/app_core.rs`)

Zalo's server gives no older one-to-one messages, so they come from the official app's last backup. The user types the data access code (`backup::access_code`; none is needed when the Zalo account itself protects the backup), `finish_restore` fetches and unlocks the backup key, and `History::add_restored` adds what is missing.

- Zalo counts wrong codes and blocks after too many. Send `chat_backup_key` only for a code the user just typed, and never retry it.
- Only read: never call the backup `remove`, submit-key or change-key requests.
- Hidden chats are left out. If their list cannot be read, stop; do not restore without it.
- Groups and My Cloud are left out because paging already loads them.

## Constraints

- Never add trackers: no ads, analytics, crash-reporting or telemetry SDKs, and no calls to Zalo's logging hosts (such as `log.api.zaloapp.com` and `qos-talk.zaloapp.com`). Device fields sent to Zalo stay random or fixed, never read from the phone.
- Log only response shapes (keys, lengths, counts) and prompt/error text, as `log_question_shape` does; never tokens, passwords or friend names.
- `slint` and `slint-build` are pinned to the same exact version; bump them together.
- App code is GPL-3.0-only because of Slint's GPL option.
- Never reuse Zalo's package name, signing key, icons, fonts or bundled native libraries. `analysis/` and the `.apkm` are reference material only.
- Android TLS uses bundled Mozilla roots through `webpki-root-certs`; do not replace this with the JVM verifier without packaging its support.
- `dist/zrust.apk` is signed with a local debug key and is not for distribution.
