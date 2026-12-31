# Product

<!-- impeccable:product-schema 1 -->

## Platform

android

## Users

Privacy-minded Zalo users, mostly in Vietnam. They need Zalo for everyday chat because the people they talk to are on it, but do not want the official app's trackers.

## Product Purpose

zrust is an unofficial Zalo client that aims to replace the official app for everyday chatting. It succeeds when a user can do their daily chatting in it without going back to the official app.

It is not there yet: the current build is an early milestone (see Capabilities and Constraints).

## Positioning

Zalo chat with no trackers: no ads, analytics, crash reporting or telemetry, no calls to Zalo's logging hosts, no contact with GitHub before the user asks for an update, and random or fixed device details instead of the phone's own. Zalo's servers still see the account, IP address and messages, so never claim that zrust hides the user from Zalo.

Also true, but secondary: it sends no "received" or "seen" receipts, it contains only chat, and its code is GPL-3.0-only.

## Operating Context

- Used on a personal phone with the user's real Zalo account. The conversations are private.
- First use is a phone number and password sign-in. Zalo may interrupt it with a security question, a "pick your friends" check or a captcha, and a wrong answer means trying again.
- After that, the routine is: open the app, scan recent conversations, open one, read, reply.
- Conversations are one-to-one chats, groups, and My Cloud (the user's own notes and files).

## Capabilities and Constraints

Works today:
- Sign-in with Zalo's challenges, and a saved session restored at launch.
- Recent conversations, message threads with message times, photos and stickers, and group member lists.
- Unread markers in the inbox, kept on the phone and never reported to Zalo.
- Live updates while the app is on screen. Only when they are down or loading fails, the inbox shows a Refresh button and an open chat says so.
- Opening a photo full screen, without zoom.
- Messages of official accounts and shared links as cards with buttons (not tried with Zalo).
- Copying a message, and opening a link after its full address is shown.
- Sending text. A message counts as sent only when Zalo confirms it; otherwise the draft stays and the app never resends by itself.
- Older messages in groups and My Cloud, as far back as Zalo keeps them.

Written, but not tried with Zalo: replying to a message with a quote; reactions, to see and to send; recalling one's own message, after a question; removing what others recall; downloading files and videos, to save them or open them with another app; starting a chat from the friends list; pictures of people who are not friends, which can be turned off; and read-only profiles. Another person's phone number is never shown.

Not available today: background notifications (written, off by default, but not tried with Zalo), sending anything other than text (there are buttons for photos, videos, files and stickers, but only a small file to My Cloud has been proven), older one-to-one history from the server, QR or SMS sign-in, registration, password reset, voice calls (being built, incoming ones not tried with Zalo, and not in the released app). Reading the official app's message backup is in progress in `src/backup.rs` and not yet connected to the app.

Constraints:
- Android 8.0 or later, arm64 only. A Rust core with a Kotlin (Jetpack Compose) interface.
- Zalo's protocol is undocumented and can change. Zalo may restrict accounts that use third-party clients, and users must be told this.
- Zalo allows one chat socket per session, and one phone app per account: the later sign-in ends the other one, in both directions.
- Saved messages are unencrypted in the app's private storage. "Log out" asks Zalo to end the session and lets the user keep or delete them. Zalo has not yet accepted that request in a live try, so the app says when the session may still be active.
- When a group hides its members, ordinary members see only the owner, the admins and themselves.
- Distributed as releases on GitHub, signed with the project's release key. An APK from `build.ps1` or from the Actions of a commit has a debug key and is not for distribution.
- Interface language: Vietnamese and English. The interface has both; the core's status and error texts and the previews such as "[Photo]" are English only.

Undecided:
- Which missing features come first on the way to a main chat app.

## Brand Commitments

- Name: zrust, described as an "Unofficial Zalo client". App ID: `app.zrust.unofficial`.
- Always state that it is not affiliated with or endorsed by Zalo or VNG.
- Never use Zalo's package name, signing key, icons, fonts or bundled native libraries.

## Evidence on Hand

- `README.md`: a real-account sign-in and inbox load, tested on a Samsung SM-G998U (Android 15).
- `APK_ANALYSIS.md`: protocol findings and live observations.
- `android/src/main/`: the current interface; its texts are in `res/values` and `res/values-vi`.

There are no testimonials, user numbers, user research, security audit or press. Do not invent them. Use made-up names and messages in mockups, never real friends or chats.

## Product Principles

1. **No trackers, ever.** A feature that needs one is not added.
2. **Everyday chat comes first.** Prefer work that removes a reason to go back to the official app.
3. **Say what really happened.** Show unconfirmed, refused, missing and incomplete states plainly, and never show a message as sent without Zalo's confirmation.
4. **Be honest about risk and limits.** Users should know the account risk and what Zalo can still see.
5. **Private by default.** Do not signal the user's activity or expose their content beyond what chatting requires.

## Accessibility & Inclusion

Undecided: no required standard has been set. The code has screen-reader labels for conversations, messages, pictures and challenge choices; keep them. TalkBack has not been tested on a phone.
