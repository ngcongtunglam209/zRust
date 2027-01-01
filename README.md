# zrust

An unofficial Zalo client for Android, with a Rust core and a Kotlin interface. It has only chat, and no trackers.

*Ứng dụng Zalo không chính thức cho Android, viết bằng Rust và Kotlin. Chỉ có trò chuyện, không có quảng cáo hay trình theo dõi. Giao diện có tiếng Việt và tiếng Anh, nhưng thông báo trạng thái và lỗi vẫn bằng tiếng Anh.*

> [!WARNING]
> zrust is not affiliated with or endorsed by Zalo or VNG. Zalo's protocol is undocumented and can change, and Zalo may restrict accounts that use third-party clients. Use an account you can afford to lose.

zrust is an early build. It can replace the official app for reading and sending text while it is open, but not yet for everything else: see [What does not work](#what-does-not-work).

## No trackers

- No ads, analytics, crash reporting or telemetry, and no calls to Zalo's logging hosts.
- zrust connects only to the Zalo servers used for sign-in and chat. There are two exceptions. With [notifications](#notifications) on, Google passes on what Zalo sends to wake zrust. The other is GitHub, and only when you tap "Check for updates" under [Updates](#updates) in the settings: GitHub then sees your IP address and that you use zrust.
- Zalo requires a device ID at sign-in. zrust sends a random one, not your phone's advertising ID or IMEI. The other device details it sends are random or fixed.
- No "received" or "seen" receipts are sent.

Zalo's servers still see your account, your IP address and your messages. zrust does not hide you from Zalo.

### What Zalo's own app contains

This comes from reading the decompiled Zalo for Android 26.12.02 (build 261202911) in December 2026. It shows what the app has code for. No network traffic was captured, so it does not show what is sent for a given account, how often, or what Zalo does with it. Much of it is switched by settings from Zalo's servers, and some of it needs a permission you can refuse.

| | Zalo's app contains | zrust |
|---|---|---|
| Ads | Google Mobile Ads and Adtima (VNG's ad SDK), with requests for ads in the message tab and in groups | None |
| Analytics | Google Analytics for Firebase, Firebase Performance, Remote Config and A/B Testing | None |
| Crash reports | Firebase Crashlytics, turned on in code | None |
| Zalo's own logs | Two logs of what you do in the app, sent to `qos-talk.zaloapp.com` and `log.api.zaloapp.com`: about 1,300 numbered events and more than 300 named ones, such as opening a group's member list or a photo | Never contacts these hosts |
| Device IDs at sign-in | 32 fields, among them the advertising ID, Android ID, IMEI and MAC address (new Android versions hide the last two) | A random device ID; the other details are random or fixed |
| Installed apps | Code that answers a command from the server with the name, package and version of the apps it can see; the manifest names about 180 apps, among them banks, wallets and other chat apps | Does not look at other apps |
| Location | Code that sends the position, cell tower and Wi-Fi access point without asking, every 6 hours by default, if the location permission is granted | No location permission |
| Wi-Fi | Code that records the network's name and the names of nearby networks when the network changes | Not read |
| Contacts | Uploads names and phone numbers | No contacts permission |
| Permissions | 76 | Internet access, four for notifications, one for the app lock, one to install its own updates, and six for voice calls: the microphone, using it while the app is not on screen, changing the sound settings, vibrating, lighting up a locked phone for a call, and turning the screen off at the ear |

Not found in Zalo's app: the Facebook SDK, AppsFlyer, Adjust and Sentry. Whether message text enters any of these logs was not checked.

## What works

Signing in:

- Phone number and password, through the endpoints of Zalo's Android app.
- The checks Zalo may add: a security question, choosing your friends from pictures, two-step verification, or a captcha. A wrong answer lets you try again.
- Two-step verification: Zalo sends the code to your email, your phone number or a device you used recently, whichever it offers. Calling Zalo to get a code is not supported.
- The session is saved on the phone and restored at the next launch.
- Log out asks Zalo to end the session and removes it from the phone. You choose whether to keep the saved messages.
- Zalo allows one phone app per account: signing in to Zalo's own app on a phone ends zrust's session, and signing in to zrust ends that one. zrust then says so and asks you to sign in again; the saved messages stay.
- Messages you send from zrust reach the other person and show in Zalo on a computer, but Zalo's own Android app does not show them when you sign in to it again later.

Reading:

- Recent conversations: one-to-one chats, groups and My Cloud, with the time of the last message and a crossed-out bell on those muted in Zalo. You can search them by name. The pictures of groups should show too, but that has not been tried with Zalo; those of people show for your friends, also beside their messages in a group. For that zrust asks Zalo for your friends list at most once a day by itself, and keeps their IDs, names and picture addresses on the phone until you log out.
- Pictures of people who are not friends: beside their messages in a group, in the list of conversations and in the member list. This has not been tried with Zalo. zrust asks Zalo for the member list of a group you open, or for the profile of someone who wrote to you, and again after a day or more if the app has restarted. Their IDs and picture addresses stay on the phone until you log out. You can turn this off in Settings, under "Profile pictures"; then zrust does not ask for them.
- Unread conversations have a bold title and a dot. zrust keeps track of this only on the phone: opening a chat here does not mark it as read in Zalo's own apps. Answering on another device clears the dot here, and so should reading there, but that has not been tried yet.
- Messages with times and day separators. Photos and stickers are shown, and a tap opens a photo full screen; voice is only labelled. Hold a message to copy its text, or one of your own for a menu; tap a link to see its full address, then copy or open it.
- Messages of official accounts and shared links as cards, with their pictures and buttons. This has not been tried with Zalo. A button can open a link, after showing its address, or write a quick answer into the message box for you to send; others are greyed out. Messages with a layout of Zalo's own, such as bank cards, show only their text.
- Older messages in groups and My Cloud, as far back as Zalo keeps them.
- Older one-to-one messages, restored from a message backup made in Zalo's own app. Backups protected by your Zalo account need no code; a 6-digit PIN or 64-character code is asked for. Their photos are only labelled, and hidden chats are skipped.
- Group members, with the owner and admins marked.
- Live updates while the app is on screen. When they stop working, the inbox shows a Refresh button and an open chat says so.

Sending:

- Text in one-to-one chats, groups and My Cloud.
- A message counts as sent only when Zalo confirms it. If it does not, the text returns to the message box and nothing is sent again by itself.
- Each conversation keeps its own unsent draft while the app is open.

Display:

- A bar at the bottom leads to the conversations, your contacts, and your own tab, which has your profile, My Cloud once it has a message, and the button for the settings. The number on it counts unread conversations that are not muted.
- Light or dark theme, accent colour (from Android 12), text size and language follow the phone's settings. The interface is in Vietnamese and English.

Calling:

- Voice calls with one person, both ways. Both people heard each other on one phone with a real account, in short calls (2027-01-01). Longer calls, the ringtone and vibration, mute and the loudspeaker have not been tried.
- Taking calls is off until you turn it on under Calls in the settings. While zrust is in the background, a call reaches you only with [notifications](#notifications) on.
- The caller's app names the server that carries the sound, and zrust, like Zalo's app, connects to it before your phone rings. Someone with a changed app could learn your IP address this way.
- Zalo hands out the key of a call, so calls are not end-to-end encrypted. Video and group calls do not work.

## What does not work

- [Notifications](#notifications) without Google Play services. Nothing then happens while the app is in the background.
- Sending voice.
- Sending photos, videos, files and stickers: the buttons are there, but only a file under 1 MB to My Cloud has been tried with Zalo. It arrived.
- Replying to a message: hold it and choose Reply. A reply can only be text, and links, locations and other special messages cannot be replied to yet. Replies from others show who and what they answer.
- Reactions: hold a message and choose one of six; a tap on your own takes it back. Under a message zrust shows how many people chose each emoji, not how often they tapped it, and only for reactions Zalo has sent it. You get no notification for a reaction.
- Recalling a message: hold one of your own. zrust asks first, says when Zalo refuses or does not confirm it, and sets no time limit of its own. A one-to-one message you just sent can be recalled only after Zalo has sent back its number. When someone else recalls a message, its text, picture and downloaded file are removed here too, and its text also from the replies to it, but not what you saved.
- Starting a chat with a friend: the Contacts tab shows your friends with name and picture, and you can search them by name. This has not been tried with Zalo. The list is asked for as described above, and when you tap "Refresh". Nothing is sent before your first message. Finding people by phone number and friend requests are not there.
- Profiles: the screens are there, but have not been tried with Zalo. Yours opens from the Me tab, another person's from the title of a one-to-one chat or the member list of a group. They have the photo, cover photo, username, introduction, gender and birthday, as far as Zalo sends them. A phone number is shown only on your own profile, even if Zalo sends another person's. Profiles cannot be changed here.
- Downloading files and videos: nothing is fetched before you tap "Download", and at most 100 MB. You can then save it where you like, or open it with another app. zrust only saves apps, scripts, web pages and certificates, because opening one can install or run something. What you do not save is deleted when zrust starts again or you log out.
- Playing voice messages, and playing videos inside zrust.
- Older one-to-one messages without a backup, because Zalo's servers do not hand these out. A backup protected by a Google account cannot be restored.
- Sign-in by QR code or SMS code, registration and password reset.
- Status and error texts, and previews such as "[Photo]", in Vietnamese. They are English in both languages.
- TalkBack: the screens have labels for it, but it has not been tried on a phone.

Known limits:

- Saved messages are stored unencrypted in the app's private storage, also with the [app lock](#app-lock). They hold one account: if you keep them when logging out, they are replaced when another account signs in.
- Zalo refused the first log-out request tried on a real account. The request has been corrected since and not tried again, so the app tells you when Zalo did not confirm a log-out.
- Zalo may refuse a device it does not trust, or ask for a check zrust does not know. The app then shows Zalo's error and you start over.

## App lock

"Lock zrust", under App lock in the settings, is off until you turn it on.

- zrust then shows nothing until you pass the phone's own check: fingerprint, face, or its PIN, pattern or password. It asks each time it starts, and again after 30 seconds or more away. zrust has no PIN of its own and learns only whether the check was passed.
- It keeps out someone who holds your unlocked phone. It does not encrypt the saved messages or the sign-in, and someone who knows the phone's PIN can open it.
- Android then blocks screenshots of zrust and hides it in the list of recent apps.
- Notifications still show messages, and can be answered without the check. Turn on "Hide sender and message" to stop both.
- If you remove the phone's screen lock, zrust stays locked until you set one again.

## Notifications

zrust can notify you of new messages. This is off until you turn it on under Notifications in the settings, because Google then takes part:

- Zalo wakes zrust through its own Firebase project, and zrust connects for a moment to get what is new. This needs Google Play services. Google sees when something comes and what Zalo puts in it, which can include messages. zrust uses none of Google's libraries for this.
- It was tried on one phone, for one evening (2027-01-01). A phone that lay idle for hours and the use of the battery were not tried.
- Turning notifications off or logging out tells Zalo to stop sending and deletes the address at Google. This has not been tried on a real account yet.
- Zalo may send to one app only, so its own app on the same phone may stop notifying you.
- A notification shows the conversation, the sender in a group, and the text. Whether the lock screen shows them too is a setting of the phone; there is a switch to hide them everywhere.
- After "Force stop" in the phone's settings, nothing comes until you open zrust again.
- Conversations muted in Zalo stay silent, even when someone mentions you there. zrust reads the list each time it connects, so a change made elsewhere can take until the next connection. If the list cannot be read, muted conversations notify too.
- Signing in to zrust signs Zalo's own phone app out, so zrust is then the only app that can notify you on the phone.
- You can reply in the notification, unless the sender is hidden. If the reply is not sent, a notification says so and the text is in the draft of that conversation; zrust never sends it again by itself. A draft is lost when zrust ends.
- No receipts are sent, and a tap opens zrust, not the conversation.

## Updates

"Updates" in the settings shows the installed version and has a "Check for updates" button. zrust contacts GitHub only when you tap it, and again when you tap the download button. It sends no account or device details, but GitHub sees your IP address.

- The newest [release](../../releases) of this repository is offered if its version is higher. The download is checked against the SHA-256 that GitHub gives for it, and Android asks you before it installs anything. The first time, Android also wants you to allow zrust to install apps.
- Android accepts an update only if it is signed with the same key as the installed app. The releases are signed with the key whose certificate has this SHA-256; `apksigner verify --print-certs zrust.apk` shows it:

  `39:D5:92:85:09:D2:D8:74:90:80:EB:E7:50:9A:84:4C:69:B7:B7:D0:A1:5C:C9:B1:F8:3B:B2:FB:E3:1C:55:ED`
- An APK that you built yourself, or took from Actions, has another key. To change to a release, you have to remove zrust first, which deletes its sign-in and saved messages.

## Requirements

- Android 8.0 or later on an arm64 phone.
- An APK from [Releases](../../releases). If there is none yet, or you want a newer commit, build it yourself or take the test build of a commit on `main` from its run under [Actions](../../actions/workflows/build.yml) (GitHub sign-in needed). Each of those test builds is signed with a new debug key, so it cannot update an earlier install.

## Build

The build script is for Windows and PowerShell. It expects these under `tools\`, which is not in the repository:

| Folder | Contents |
|---|---|
| `tools\jdk` | A JDK (built with Eclipse Temurin 21) |
| `tools\android-sdk` | Android SDK Platform 36 and Build-Tools 36.0.0 |
| `tools\mingw64` | MinGW-w64 GCC (built with WinLibs 16.2.0) |
| `tools\cmake`, `tools\ninja` | CMake and Ninja |
| `tools\cargo-tools` | `cargo-apk2` |
| `tools\cargo-home` | Cargo's home directory |

It also needs Rust with the `aarch64-linux-android` target and Android NDK 27.2.12479018. The NDK is looked for under `%LOCALAPPDATA%\Android\Sdk\ndk`; set `ANDROID_NDK_ROOT` if yours is elsewhere.

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\build.ps1
```

The first build also downloads Gradle and the Android libraries and checks each file against the checksums in `android/gradle/`. The script runs the interface's tests and makes two APKs:

- `dist\zrust.apk` is zrust.
- `dist\zrust-test.apk` shows made-up conversations. It has no Rust core and no internet permission, and installs beside zrust.

The script creates a debug keystore in `signing\` if there is none, so both APKs are signed with a debug key. Notifications need the API key of Zalo's Firebase project in `signing\firebase.key`, or in `FIREBASE_KEY` among the repository's secrets; it is in the resources of Zalo's APK as `google_api_key`, and not in this repository. Use your own keystore before giving an APK to anyone.

Install it on a phone with USB debugging turned on:

```powershell
& "$env:LOCALAPPDATA\Android\Sdk\platform-tools\adb.exe" install -r .\dist\zrust.apk
```

### Making a release

The app is released by pushing a tag. Set the new version, three numbers from 0 to 255, in `Cargo.toml`, build once so that `Cargo.lock` follows, and commit both. Then tag that commit; the text of the tag becomes the release notes, which the app shows as plain text:

```powershell
git tag -a v0.2.0
git push origin v0.2.0
```

The workflow builds and tests the app, signs it with the key in the repository's secrets `RELEASE_KEYSTORE_BASE64`, `RELEASE_KEYSTORE_PASSWORD` and `RELEASE_KEY_ALIAS`, and publishes it with its SHA-256. It stops if the tag is not the version in `Cargo.toml` or not higher than the last release. Without the secrets, as in a fork, it makes no release.

## Tests

Host tests need the same tools on the path:

```powershell
$t="$PWD\tools"; $env:TEMP=$env:TMP=$env:TMPDIR="$PWD\.tmp"; $env:CARGO_HOME="$t\cargo-home"; $env:PATH="$t\mingw64\bin;$t\cmake\bin;$t;$env:PATH"
cargo test
```

They cover the password cipher, request signing and encryption, challenge and message parsing, saved messages and paging, message times, a chat-socket sign-in against a local fake server, and which actions the app refuses while it is busy or signed out.

The interface's own tests run with `build.ps1`. Nothing here covers the app on a real phone or the real Zalo; that is checked by hand.

## How it works

zrust is a Rust library with a Kotlin interface, written with Jetpack Compose, on top of it.

| File | Role |
|---|---|
| `src/mobile.rs` | Zalo's mobile protocol: device registration, request signing and encryption, sign-in and its checks, the chat requests |
| `src/socket.rs` | The chat socket used for live updates and sending |
| `src/call.rs`, `src/relay.rs`, `src/sound.rs` | Voice calls |
| `src/history.rs` | Messages kept on the phone |
| `src/app_core.rs` | The state machine on top of the protocol code |
| `src/bridge.rs`, `src/events.rs` | What the Kotlin interface calls, and the events it gets back |
| `android/` | The interface; see [its README](android/README.md) |

The protocol was read from Zalo's Android app, version 26.12.02 (version code `261202911`). zrust presents itself to Zalo as that app. The findings, request details and what was seen on a real account are in [APK_ANALYSIS.md](APK_ANALYSIS.md).

Two open-source projects were used to cross-check them: [`hafphongg/zalo-api`](https://github.com/hafphongg/zalo-api) for device registration and the friend check, and [`hailinhmacduc/ZolaKit-Swift`](https://github.com/hailinhmacduc/ZolaKit-Swift) for the chat requests.

`vendor/zalo-proto` is an older desktop and web implementation. It is kept for reference and is not part of the build.

If an ad blocker blocks `centralized.zaloapp.com`, sign-in stops before the password is sent. That host is Zalo's device registration, which its own app also uses at sign-in. Allow it for zrust.

## Tested on

One phone, a Samsung SM-G998U with Android 15, and one real account. On it, sign-in with the friend check, the inbox, live one-to-one messages, sending to a one-to-one chat and a group, photos, stickers and an older group page have worked. That was with the earlier Slint interface on the same Rust core. With the Kotlin interface, the one that is released, these have worked on that phone: opening with a saved session, signing in again, two-step verification, text, notifications with a quick reply, a muted group staying silent, sending a small file to My Cloud, noticing that Zalo ended the session, recalling a message, replying, reactions, downloading a received file, a chat read on another device losing its dot, and the app lock.

Not yet seen on a real account: the security question, the captcha, a wrong two-step code, and a group message arriving live.

## Licence

zrust is GPL-3.0-only. See [LICENSE](LICENSE).

The two reference projects above and `vendor/zalo-proto` are MIT-licensed. Their notices are in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

zrust's app ID is `app.zrust.unofficial`. It does not use Zalo's package name, signing key, icons, fonts or native libraries, and contributions must not add them.
