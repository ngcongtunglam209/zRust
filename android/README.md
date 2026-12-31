# Kotlin interface

How the parts fit, for whoever adds a screen. Building is described in the main README.

- `Core.kt` lists the commands of the Rust core and `Event.kt` what it reports. `RustCore` (release build) calls `src/bridge.rs`; `FakeCore` (debug build) plays the core with made-up data, and its comment says how to reach each screen.
- `AppState` is the only state that matters. It lives as long as the process, because the core cannot be asked again. A command is called as `state.core.signIn(...)`; its result comes back through `AppState.onEvent`, always on the main thread and in order, so a command that returns `true` has returned before its event arrives.
- A screen is one file with its state class, which has its own `onEvent`, and a composable that takes `AppState`: see `Inbox.kt`. Add the state class to `AppState` and the screen to `App` in `MainActivity.kt`.
- `state.open(Screen.X)` shows a screen and `state.back()` leaves it, also for Android's Back button. A screen that needs Back for something first, such as an open photo, adds its own `BackHandler`.
- `Theme.kt` has the colours, `Components.kt` the shared parts and symbols. Use those before adding another. Start a screen with `Modifier.screenPadding()`; the space at the bottom belongs to its list or text box.
- `Attach.kt` copies what the user picked into the cache, because the core reads files by path, and deletes the copy when it is sent, cancelled or failed. Nothing is sent before the user agrees in a dialog that names the conversation. Opening a picker closes the chat connection for a moment, unless notifications are on; the core waits for it.
- `Notify.kt` has everything about notifications: `NotifyState` decides what is new and can be tested without Android, `Notifier` talks to Android, and `WaitService` keeps the process and the chat connection. Start the service only while the app is on screen. A notification must keep its public version without names and text, and respect "Hide sender and message".
- Every text is in both `values/strings.xml` and `values-vi/strings.xml`. The core's own status and error texts are still English only.
- Never put a password, captcha answer or access code in `rememberSaveable`: Android writes that outside the process. Never log an event or an exception that can quote one.
- After changing `UiEvent`, follow the comment on the test in `src/events.rs`. After changing a dependency, write `gradle/verification-metadata.xml` again (`--write-verification-metadata sha256`) and build once with an empty `GRADLE_USER_HOME` to prove it is complete.
