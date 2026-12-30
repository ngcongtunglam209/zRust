package app.zrust.unofficial

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue

enum class Screen { INBOX, THREAD, MEMBERS, ACCOUNT }

/**
 * What the screens show. It lives as long as the process, because the core cannot be asked for its
 * state again, and an activity can come and go. Use it on the main thread only.
 */
class AppState(val core: Core) {
    /** The storage could not be used, so nothing else works. */
    var startFailed by mutableStateOf(false)
        private set

    /** The account's name, or null when signed out. */
    var account by mutableStateOf<String?>(null)
        private set
    var busy by mutableStateOf(false)
        private set
    var status by mutableStateOf("")
        private set
    var statusIsError by mutableStateOf(false)
        private set

    /** The screen shown while signed in. */
    var screen by mutableStateOf(Screen.INBOX)
        private set

    val inbox = InboxState()
    val signIn = SignInState(core)
    val members = MembersState()
    val accountPage = AccountState()
    val chat = ChatState(core)
    val pictures = PictureState(core)
    val attach = AttachState()
    val stickers = StickerState(core)

    /** `post` must run its argument later, on the main thread, in order. */
    fun start(dataDir: String, post: (() -> Unit) -> Unit) {
        val error = core.start(dataDir) { event -> post { onEvent(event) } }
        startFailed = error != null
        if (error == null) account = core.restoreSession()
    }

    /** Every part takes the events it needs, so a new screen adds its own state class here. */
    fun onEvent(event: Event) {
        when (event) {
            is Event.Busy -> busy = event.on
            is Event.Status -> showStatus(event.text, event.error)
            is Event.Failed -> showStatus(event.message, true)
            // The sign-in screen says what to do until the core has something to say.
            is Event.AskQuestion, is Event.AskCaptcha -> showStatus("", false)
            is Event.SignedIn -> {
                account = event.account
                screen = Screen.INBOX
                statusIsError = false
            }
            Event.SignedOut -> {
                account = null
                screen = Screen.INBOX
            }
            else -> {}
        }
        inbox.onEvent(event)
        chat.onEvent(event, inbox.conversations)
        pictures.onEvent(event)
        attach.onEvent(event)
        stickers.onEvent(event)
        signIn.onEvent(event)
        members.onEvent(event)
        accountPage.onEvent(event)
    }

    fun open(next: Screen) {
        screen = next
    }

    fun openThread(conversation: Conversation) {
        chat.open(conversation)
        attach.cancel() // picked for another conversation
        stickers.close()
        screen = Screen.THREAD
    }

    /** Marks the conversation as read, on this phone only: Zalo is not told. */
    fun markOpened(id: Long) {
        inbox.change(id) { it.copy(unread = false) }
        core.markOpened(id)
    }

    /** What the Back button does on every screen but the inbox. */
    fun back() {
        screen = if (screen == Screen.MEMBERS) Screen.THREAD else Screen.INBOX
    }

    private fun showStatus(text: String, error: Boolean) {
        status = text
        statusIsError = error
    }
}
