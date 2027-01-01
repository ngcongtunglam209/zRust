# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

@AGENTS.md

## What this is

`zrust`: an unofficial, Android-only (arm64-v8a) Zalo client: a Rust core with a Kotlin (Jetpack Compose) interface in `android/`. README.md lists what is and is not supported.

## Commands

Windows, PowerShell. Build `dist\zrust.apk`, and `dist\zrust-test.apk`, the same interface on made-up data (`FakeCore`), which installs beside it:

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

- Host `cargo test` compiles all the Rust code; the Kotlin unit tests run in `build.ps1`. The chat socket loop, the answers of the real Zalo and the interface need a physical device.
- Tests of `src/app_core.rs` must not reach Zalo: a session without a user ID stops every request before the network. `LIVE` is shared by every core in the test process, so nothing outside `set_visible` and `set_stay_connected` may make `Live::wanted` true, or `keep_live` starts for all of them.
- The APK build warns that `FILE_NOTE` and `VIDEO_NOTE` are unused. Keep both: a Kotlin test compares them with `strings.xml`.
- `analysis/`, `tools/`, `signing/`, `dist/` and `target/` are git-ignored, so a root search skips them. To search the decompiled APK, pass `analysis/` as the path.

## Architecture

- `src/lib.rs`: only the module list. The manifest and the activity are in `android/`; Gradle builds the app, and `cargo apk2` only finds the NDK for the library.
- `src/store.rs`: platform-neutral private file I/O (mode 0600), used for the mobile advertising ID and `zalo-session.json` in the app's internal data directory.
- `src/mobile.rs`: host-testable mobile protocol client. It handles ZAID Android device registration, request signing/encryption, the password cipher, native security questions, H5 friend verification, captcha parsing, response parsing, and the mobile chat REST inbox. Keep crypto/message-parser vectors in its tests.
- `src/socket.rs`: host-testable chat socket (X25519 + AES-256-GCM sign-in, pings, decoded pushed frames). `mobile::parse_pushed_messages` reads the messages in them.
- `src/sound.rs`: host-testable sound of a voice call: Opus and the buffer for what arrives.
- `src/media.rs`: host-testable photo, video and file sending: what leaves the phone, the upload over HTTP, and the message body.
- `src/call.rs` + `src/relay.rs`: host-testable voice calls: the commands, and the relay with its encryption.
- `src/app_core.rs`: host-testable state machine on top of `src/mobile.rs`. It owns the login `Attempt`, the inbox load, and session persistence. Any interface can drive it, so keep Android and Kotlin types out of it.
- `src/bridge.rs` + `src/events.rs`: the JNI side of the core and the JSON of its events, for the interface in `android/`. `events.rs` is host-tested; the JSON carries names and messages, so never log it. Read `android/README.md` before adding a screen. In `android/`, `ChatState.kt` holds the drafts, the sending state and paging: a failed message goes back in front of its own conversation's draft and is never resent, and `chatRows` gives every message its own key, because several can have the ID 0 and two equal keys crash the list.
- `vendor/zalo-proto`: old desktop/web implementation, retained for reference; do not link it. `analysis/` holds the APK decompile and mobile reference material.
- `APK_ANALYSIS.md`: protocol findings behind `src/mobile.rs` (request fields, Zalo error codes, live-login observations). Read it before changing a request or challenge.

### Login flow (`src/app_core.rs`)

UI callback -> `Core::sign_in`, `answer_question` or `answer_captcha` -> `start_attempt(Step)` -> Tokio `RUNTIME` -> `finish_attempt` -> `handle_response` -> `UiEvent` -> `Core::emit` -> `events::encode` in `src/bridge.rs` -> `AppState.onEvent` on the main thread. Async code never touches the UI directly; it emits a `UiEvent`.

`Core`'s methods are the commands of any interface. `Core.flags` decides whether a command is refused; `AppState.busy`, `ChatState.sending` and the like only mirror it. `on_event` can run with `flags` locked, so it must only post the event to the UI thread.

On every fresh attempt the app registers a ZAID Android device identity. It then sends a `GET` to `/api/register/activeAccountByPassword` with Android app parameters. Zalo can answer with a native security question, an H5 friend-selection challenge, or a captcha bitmap. Challenge state (device profile, question choices, selected answers, `pwd_token`, captcha token/answer, H5 secure URL/session token, verification token) is carried between steps in `Core.attempt`, in memory only.

- `Step` is what the user just submitted; `Attempt.mode` picks the endpoint. A captcha can interrupt any mode, so `Step::Captcha` retries the current mode's request.
- `finish_attempt` works on a clone of `Attempt` and writes it back only when the final request returns a response, so a transport error leaves the previous step's state for a retry. The exception is an accepted H5 answer: its token is saved before `verifyAccount`, and changing the selection discards it (`VerifyAccount` goes back to `H5`).
- A wrong H5 answer comes back as `error_code: -1003` with an empty message. `ask_h5_question` then fetches the question again on the same H5 session and replaces the list.
- Choice pictures (`thumb`/`avatar`) load after the question is shown and are matched to rows by URL. They are optional: a failure must never block sign-in.
- Two-step verification (`Mode::TwoStep`) reuses the question: its choices are the ways to receive a code. `Step::Question` makes Zalo send a real one and `Step::Code` checks it. Never send or check a code without the user's tap, and never repeat either: Zalo counts them. `two_step_url` accepts only Zalo's own host, because the code goes there. The address holds the session of the check: never log it.
- `handle_response` recognises challenges by the fields in the response, not by error code: the same H5 challenge has been seen under different codes.
- The interface passes phone and password again with every step, so do not clear them while a challenge is showing.

The app is a **mobile** client, not desktop/web: `type=2`, `client_type=1`, distributor `GOO`, app version `261202911`. The password cipher uses the APK's AES-128-ECB zero-padding rule, not PKCS#7. The mobile advertising ID is persisted in `mobile-advertising-id`; the completed session is in `zalo-session.json`.

A restored session is only read from disk, not revalidated with Zalo.

### Inbox flow (`src/app_core.rs` + `src/mobile.rs`)

After sign-in or session restore, `load_messages` reads the saved session and calls `mobile::MobileClient` to load the group list, recent one-to-one messages (`femc`), and preload previews. Group names and message sender names become conversation titles; a profile lookup fills unresolved one-to-one titles, and `History.names` keeps the result. Message text with `mcrypt=1` is decrypted with the session's `CrypKey`. The UI gets `UiEvent::Messages` and renders `MessageItem` previews. Each `MessageItem` also carries its thread's messages, so opening a conversation is state in `ChatState.kt` only.

The Members button on a group calls `load_members`, which requests `/group/info` with `filterType=3` (members + admins) and merges `admins` with `currentMems`. Its noised reply uses the key `md5(uid + group ID + public key)`; `/group/list` leaves out the group ID. When `setting.lockViewMember` is 1, `parse_group_members` drops ordinary members unless the user is the owner or an admin; keep that filter.

Chat REST uses the mobile session's `session_key` and `zcid`, not the desktop web cookie/session path. The login response does not include `zcid`, so `zcid` is now persisted with `SavedSession` on sign-in; an older saved session gets a generated `zcid` for chat. Do not log session tokens, `CrypKey`, message text, or friend names.

### Live updates (`src/socket.rs` + `keep_live` in `src/app_core.rs`)

`keep_live` holds one chat socket open while `LIVE` says the app is visible (Android `Start`/`Stop`) or stays connected, and is signed in, and reconnects with backoff. A pushed message command only triggers `finish_load_messages`; `UiEvent::Inbox` then replaces the inbox and the open thread. Zalo returns only the latest messages, so `HISTORY` keeps everything loaded so far.

- Zalo allows one socket per session and kicks the older one with command 3. `src/bridge.rs` starts one `Core` per process, so there is one `keep_live` task however often Android reopens the activity.
- `femc` and `preload` leave out ordinary one-to-one messages. `run_live` therefore saves those from the pushed frame itself (`keep_pushed`), and on connect asks for missed ones with command 121 (`request_missed`). Group and My Cloud pushes only trigger the reload, so `note_latest` can still see holes.
- For notifications Zalo wakes the app through its own Firebase project (`Push.kt` in `android/src/release`, worked on a real account 2027-01-01). `WaitService` then keeps the phone awake and calls `set_stay_connected`, for ten seconds after a push and 65 while a call rings; messages and calls come over the socket. It is off until the user turns it on, because Google passes on what Zalo sends. Do not add Google's libraries (one of them uploads logs), and never send `ack_data` back: it is tracking. Never log the token or a push's content. The project's API key is in `signing/firebase.key` and the secret `FIREBASE_KEY`, never in the repository. Turning notifications off or signing out tells Zalo to stop (`unregister_push`, untried) and deletes the token at Google (`stopPushes`, untried), because Zalo answers 0 to anything and an ended session cannot tell it. What is saved stays until Google confirms, so the next start tries again; neither may hold up a sign-out. Off screen the inbox reloads at most every `HIDDEN_RELOAD_GAP`, and after `LONG_AWAY` the socket is opened anew, because a phone that slept can hold a dead one.
- `run_live` asks for the muted conversations once per connection (command 620) and keeps them in `Flags::mutes`; `emit_inbox` sets `Conversation.muted` from it. The request only reads; send nothing that changes a mute. A failed answer keeps the last list, or none, so everything notifies.
- Zalo allows one phone app per account: the later sign-in ends the other, in both directions. Only code 102 from `/group/list` may sign the user out (`session_is_over`); a socket refusal, any other code or a network failure only makes zrust ask. That sign-out keeps `messages.json` and sends no log-out request.
- Refresh shows only while `live-down` (from a failed connection until the next one works) or `load-failed` is set. Closing the socket with the screen is not a failure.
- The socket sends no delivered or seen receipts. Pushes 135 and 109 (read on another device) only clear zrust's own unread mark (`keep_reads`); they get no answer, because the only way to clear the badge on the user's other devices is the seen receipt the other person sees.

### Sending (`Core::send_text` + `run_live` in `src/app_core.rs`)

The UI calls `Core::send_text`, which calls `deliver`: it hands the message and a function that builds its body to `run_live` through `OUTBOX` and waits 20 seconds. Anything else to send goes through `deliver` too. One-to-one text and My Cloud use command 113 with a `CrypKey`-encrypted body, groups use command 201 with plain UTF-8 (`mobile::outgoing_text`).

- Only an answer of message type 4 with code 0 and the same `seq` means sent. Anything else is shown as refused or unconfirmed, and the draft stays; never resend automatically.
- A confirmed one-to-one message is saved with `id` 0, because `femc` does not return it; `add_pushed` fills in the ID by `cli_id` when Zalo sends it back. Group and My Cloud messages come back with the reload instead.
- Drafts are in `ChatState.kt`, in memory only. A failed message goes back to the draft of its own conversation.
- The message being sent has a bubble labelled "Sending...". It is not in `HISTORY`, so `Flags::sending_in` adds it again to every `Inbox` and `Older` event. If the message fails, the bubble goes and the text returns to the draft.
- Never send a test message without the user choosing the chat.

### Recalling (`Core::recall` + `History::recall`)

Worked on a real account (2026-12-31); APK_ANALYSIS.md has the commands (114 and 204).

- Only a clear yes from Zalo counts as recalled; never retry. It shares the one-at-a-time gate with sending.
- Every new way into `HISTORY` must call `hide_recalled`, and every new content field of `ChatMessage` must be cleared there.
- Delete-for-me (118/205) is not implemented: one wrong field deletes for everyone or the whole conversation. The deletion of a whole conversation that Zalo pushes is ignored.

### Reactions (`History::react` + `Core::react`)

Worked on a real account (2026-12-31).

- Never send `source` or `insight`: usage tracking. Send no 1781/1786. If Zalo refuses a reaction without them, ask the user before adding anything.
- Who reacted stays in `messages.json`; events carry only counts. What was taken back stays there too, because Zalo can repeat the older reaction.
- Every new way in must call `History::react`, which checks time and recalls.
- A recall and a reaction both end with `UiEvent::ChangeDone`, and `Flags::changing` keeps them one at a time with sending.

### Replying (`mobile::quote_property` + `mobile::quote_of`)

Worked on a real account (2026-12-31).

- A quote never keeps or sends an address. `hide_recalled` must also clear the quotes of a recalled message.
- Groups: 207 for a reply, 201 for plain text. The reply target is in `ChatState.kt`, in memory only.
- `ChatMessage.sender_id` is only for a group reply: it stays in `messages.json` and never reaches an event or a log.

### Sending stickers (`sticker_packs`, `sticker_pack`, `send_sticker` in `src/app_core.rs`)

Pack requests go over the chat socket through `ask`; a sticker goes through `deliver` like text. Their screen is `Stickers.kt`, `load_sticker_pack` refuses a pack that was not in Zalo's last list, and nothing has been tried against Zalo; APK_ANALYSIS.md says which parts are unproven.

- Never send command 1412: it replaces the account's pack list.
- Command 172 always has position -1, and only for packs from `sticker_packs`. Another position may add the pack to the account.
- The extra JSON of a sticker is Zalo's usage tracking. Keep its length 0.
- No sticker pictures, pack names or icons in the repository or the APK; they load from Zalo hosts at run time.

### Sending photos, videos and files (`src/media.rs` + `send_media` in `src/app_core.rs`)

`send_media` takes a path, a `SendAs` value, and a chat, reports the uploaded bytes as `UiEvent::UploadProgress`, and returns whether it was accepted; `UiEvent::SendDone` has no error only when Zalo confirmed the message. Text, stickers and media share `start_sending`: one message at a time. Its screen is `Attach.kt`, which copies the picked item to the app's cache and deletes it afterwards. Only a small file to My Cloud has been proven (2026-12-31, opened in Zalo on a computer). Zalo's Android app shows no message sent from zrust after it signs in again, text included, so judge a send by the recipient or by Zalo on a computer; APK_ANALYSIS.md says which parts are unproven.

- The upload carries the session key, so `upload_addresses` accepts only https on Zalo hosts, `photo.talk.zing.vn` and `*.dlmd.me`. Do not add those two to `is_zalo_url`: received pictures must not load from it.
- Send a photo as the JPEG made by `prepare_photo`, never as the user's file, which can hold the place and the date. A file goes unchanged, so the screen must show its name and `media::FILE_NOTE` before it is sent; for a video, `media::VIDEO_NOTE`. The name of a video stays on the phone.
- A failed upload sends no message. The only automatic retry is the next address in Zalo's own list. An unconfirmed message is reported and neither the upload nor the message is repeated.
- Log no file name, address or chat.

### Photos and stickers (`mobile::picture_url` + `PictureState` in `Pictures.kt`)

`ChatMessage.picture` holds the picture's address. The thread view creates a picture only near the visible area and asks `PictureState` for it, which returns it or starts loading it.

- The sender controls the address, so `picture_url` accepts only Zalo hosts. Keep that check: any other server would learn this phone's IP address and when a message is read.
- A failed picture stays failed until the user taps it or the chat socket connects again; both retry every failed picture.
- `open_photo` fetches the photo again at up to 2048 px for the full-screen view, and `PictureState` keeps only the 640 px one.
- The picture box has a fixed size, so loading does not move the scroll position.
- `MobileClient` follows redirects only to Zalo hosts, for the same reason.
- Files saved before pictures existed have no addresses; `History::refetch_for_addresses` makes paging fetch group and My Cloud messages again.

### Cards of official accounts (`mobile::card_parts` + `Card.kt`)

`ChatMessage.card` holds the parts and buttons of an official account's message or a shared link. `message_card` reads them again from the text for messages saved before that. Nothing has been tried with a real message; APK_ANALYSIS.md has the format.

- The sender chose all of it: a picture loads only from a Zalo host, a link opens only after `LinkDialog` shows it, and a quick answer only fills an empty message box. No button may send anything by itself.
- `card_parts` takes only `recommened.link` from `chat.recommended`, because the description of a contact can hold a phone number. Phone buttons stay disabled for the same reason.
- The layouts of ZInstant are not drawn, only their text.

### Receiving files and videos (`mobile::attached_file` + `media::download` + `Core::download`)

`ChatMessage.file` holds the address, name, size and MD5, all chosen by the sender. `download` looks the address up in `HISTORY`, so the interface never passes one, and saves to `downloads` in the cache under a random name. Downloading has worked on a real account (2026-12-31). The screen is `Files.kt`.

- `is_download_url` allows `*.dlmd.me` besides Zalo hosts, because a download starts only on a tap and carries no key. Pictures and video posters load by themselves, so they keep `is_zalo_url`.
- Send no key, cookie, `zcid` or device header with a download. If Zalo refuses, find out why before adding one.
- Never offer to open what is in `ONLY_SAVED` in `Files.kt`: zrust holds the install permission for its own updates, so that list keeps a received `.apk` from the installer.
- The core never opens a file. Keep the 100 MB limit, the MD5 check and `clean_file_name`.
- Signing out and app start empty the folder. No `DownloadDone` follows a cancel.
- Log the status, host and sizes only.

### Friends list (`mobile::parse_friends` + `load_friends` and `start_chat` in `src/app_core.rs`)

The list and its pictures loaded on a real account (2027-01-01); starting a chat is untried. One request returns every friend. `open_friends` sends it at sign-in or app start when the saved list is a day old or missing; otherwise only the user does, by opening the list with none held or with its button. The screen is `Friends.kt`.

- Zalo's entries also hold phone numbers, birthdays and last activity. `parse_friends` reads only `userId`, `displayName` and `avatar`; add nothing to `Friend`.
- The list is saved as `friends.json` with the account's ID, and every way of signing out deletes it. The name of a friend whose chat was started is also saved, in `History.names`.
- `start_chat` sends nothing. Do not ask for a profile per friend.
- `message_rows` puts a friend's picture beside their group messages, as an address and never an ID. It shows only once the list is held, so `load_friends` reloads the inbox.
- `find_strangers` looks up the pictures of anyone else, which is untried on a real account: `/group/info` once for the senders of an open group, or a profile per person for one-to-one chats, at most `STRANGERS_AT_ONCE` after a load. Each person is asked for once, a failure counts as no picture until the app starts again, and nobody is asked for before the friends list is held. The addresses are saved in `friends.json` and dropped at an app start when it is a day old.
- `hides_strangers` must stop the requests, not only the pictures. The switch is in `Settings.kt` and is set before `restore_session`.
- `GroupMembers.pictures` also has members that `lockViewMember` hides. Only `find_strangers` may use those, for people who wrote in the group; `events.rs` sends the pictures of listed members only.
- Only `friend.api.zaloapp.com`: the APK's other host, `friend.talk.zing.vn`, must not get the session key.

### Voice calls (`src/call.rs` + `src/relay.rs` + `Line` in `src/app_core.rs`)

Outgoing calls worked on a real account (2027-01-01): ringing, cancelling, being declined, being answered and ending, and both people heard each other clearly. An incoming call to a locked phone, woken by a push, was announced and answered, and both heard each other; the phone was silent, so its ringtone and vibration are untried, as are mute, the loudspeaker and leaving the app during a call. `call.rs` builds and reads the commands and holds the state of one call. `Line` belongs to one run of `run_live`: it feeds the call with frames, the user's commands and its time limits, and starts `relay::join`, which signs in to the relay over UDP and carries the sound (`src/sound.rs`). Every change goes to the interface as `UiEvent::Call`; `Flags::call` is what it shows, and while it is set no other call starts. The screen is `Call.kt`, and `CallPhone.kt` has the ringtone, the microphone, the earpiece, the service, and `CallActivity` for a call that is opened from its notification. APK_ANALYSIS.md says what is proven.

- Taking calls is off until `set_takes_calls`, which `AppState.start` calls again at each start; signing out turns it off. While it is on, the phone answers a push by itself, and the caller hears it ring. While it is off, a pushed call does nothing.
- An incoming call rings with the phone's own ringtone, as the ringer mode and Do Not Disturb allow (`letsCallsRing`). Every way out of ringing must reach `CallPhone.begin` or `end`.
- `CallActivity` is outside `Locked` and opens over a locked phone: it may show the call only. The caller is named there and in the notification as in a message notification.
- `Line` ends the call when nothing but this phone's own sound has come for `QUIET_LIMIT`: `relay::carry` then drops its `Media`, and `Sound::closed` reports it.
- A pushed call rings only with `ts` and `checkExpire`, not too old, and once per person and ID. zrust has no clock of Zalo's, so this and the ID of an outgoing call use the phone's.
- Dropping `Line` ends the call and leaves the relay. That happens when the socket is lost or the user signs out, and the other phone is then told nothing. `CallService` holds the socket off screen through `set_in_call`, from the user's tap to the end of the call. While a call only rings off screen, `WaitService` holds the socket. Coming back after `LONG_AWAY` renews the socket only when there is no call.
- Only `CallService` may call `set_in_call`: from the core or a test it would open the socket of every `Core` in the process.
- Never repeat a call command.
- Sound: call `Call::srtp` once, which its second answer of `None` enforces. Both directions can have the same key, so the SSRC must be random, and a packet with this phone's own SSRC must be dropped.
- Sound that is late or too much is dropped, never kept for later: every queue in `sound.rs` has a limit. Never write sound to a file or the log.
- While muted, the microphone is stopped and silence is sent. Do not send nothing: Zalo's app ends a call in which nothing arrives.
- `start` and `accept` of `CallState` need the answer about the microphone, which the switch for taking calls asks for too: a locked phone wants its PIN before that question. Every end must reach `CallPhone.end`.
- A test call rings a real phone. Never make one without the user choosing the person.
- Relay only. Never send command 432 or `p2p`, and keep `sP2P` 0: a direct connection shows the user's IP address to the other person. The caller writes the relay address of an incoming call, and Zalo sends no `servers` with it to check it against. `Call::incoming` uses it as it is, like Zalo's app, which the user chose (2027-01-01): a changed app could learn the user's IP address this way.
- End the call when there is no agreement on encryption; Zalo's app goes on without it. Never accept `srtpNoSeq`.
- Zalo hands out the key, so never call a call end-to-end encrypted.
- Keep the last byte of `SIGN_IN_EXTRA` 0: it comes from `enableVoiceRecord`.
- Never send 406 (statistics) or 420 (rating).
- Log no key, session, token, address or person.

### Older messages (`src/history.rs` + `load_older` in `src/app_core.rs`)

Near the top of a group or My Cloud thread, the thread view calls `load-older`, which fetches one page (`mfetch` for groups, `femc` for My Cloud) and adds it to `HISTORY`. `HISTORY` is saved as `messages.json` and deleted by "Log out and delete saved messages".

- `History.starts` holds, per conversation, the message ID from which nothing is missing up to the newest. Held messages below it stay hidden until paging reaches them, because time away leaves a hole. Page back from `History::cursor`, not from the oldest held message.
- In `mfetch`, `fGmi`/`fCmi` are the newer end and the optional `tGmi`/`tCmi` the older end. ZolaKit has this reversed; see APK_ANALYSIS.md.
- `History::read` renames a `messages.json` that does not parse to `messages.bad`. If the text could not be read or decrypted, return an error instead, so the good file is not set aside.
- `finish_load_messages` runs on every push, so do not page from it. It saves only when every request succeeded: without the group list, group messages can be filed under their sender.

### Restoring a backup (`src/backup.rs` + `finish_restore` in `src/app_core.rs`)

Zalo's server gives no older one-to-one messages, so they come from the official app's last backup. The user types the data access code (`backup::access_code`; none is needed when the Zalo account itself protects the backup), `finish_restore` fetches and unlocks the backup key, and `History::add_restored` adds what is missing.

- Zalo counts wrong codes and blocks after too many. Send `chat_backup_key` only for a code the user just typed, and never retry it.
- Only read: never call the backup `remove`, submit-key or change-key requests.
- Hidden chats are left out. If their list cannot be read, stop; do not restore without it.
- Groups and My Cloud are left out because paging already loads them.

### App lock (`Lock.kt`)

Tried on one phone (2026-12-31). It hides the interface and encrypts nothing.

- Only a passed check may unlock or change the switch; a check that cannot run leaves it as it was.
- Everything `MainActivity` shows goes inside `Locked`. Only `CallActivity` is outside. While it is locked nothing counts as seen, so messages still notify.

## Constraints

- Never add trackers: no ads, analytics, crash-reporting or telemetry SDKs, and no calls to Zalo's logging hosts (such as `log.api.zaloapp.com` and `qos-talk.zaloapp.com`). Device fields sent to Zalo stay random or fixed, never read from the phone.
- Log only response shapes (keys, lengths, counts) and prompt/error text, as `log_question_shape` does; never tokens, passwords or friend names.
- After changing an Android dependency, write `android/gradle/verification-metadata.xml` again and keep the Linux `aapt2` entry, which the GitHub build needs.
- The version is only in `Cargo.toml`; a release tag must match it, and the app offers only a higher one. `Update.kt` contacts GitHub only after the user taps "Check for updates".
- Another person's phone number stays in the parser: never put it in an event, in state or on disk.
- Some people use their phone number as their name. Pass every new name field from Zalo or the disk through `mobile::shown_name`.
- App code is GPL-3.0-only.
- Never reuse Zalo's package name, signing key, icons, fonts or bundled native libraries. `analysis/` and the `.apkm` are reference material only.
- Android TLS uses bundled Mozilla roots through `webpki-root-certs`; do not replace this with the JVM verifier without packaging its support.
- `dist/zrust.apk` is signed with a local debug key and is not for distribution. Releases are signed by the GitHub workflow, which never shows the key to the build.
