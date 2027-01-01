package app.zrust.unofficial

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue

enum class Screen { INBOX, THREAD, MEMBERS, ME, SETTINGS, PROFILE, FRIENDS }

/**
 * What the screens show. It lives as long as the process, because the core cannot be asked for its
 * state again, and an activity can come and go. Use it on the main thread only.
 */
class AppState(
    val core: Core,
    notifier: Notifier? = null,
    updater: Updater? = null,
    val lock: LockState = LockState(),
    phone: CallPhone? = null,
    val settings: SettingsState = SettingsState(),
) {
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

    /** Whether it has the bar at the bottom. */
    val hasTabs get() = Tab.entries.any { it.screen == screen }

    val inbox = InboxState()
    val signIn = SignInState(core)
    val members = MembersState()
    val profile = ProfileState(core)
    val friends = FriendsState(core)
    val chat = ChatState(core)
    val pictures = PictureState(core)
    val attach = AttachState()
    val downloads = DownloadState(core)
    val stickers = StickerState(core)
    val calls = CallState(core, phone, isOnScreen = { visible && !lock.locked }, nameOf = { nameOf(it) })
    val notify = NotifyState(notifier)
    val update = UpdateState(updater)
    private var visible = false
    private var callVisible = false

    /** Where Back leads from a profile. */
    private var beforeProfile = Screen.INBOX

    /** The tab that Back leads to from a conversation. */
    private var beforeThread = Screen.INBOX

    /** `post` must run its argument later, on the main thread, in order. */
    fun start(dataDir: String, post: (() -> Unit) -> Unit) {
        val error = core.start(dataDir) { event -> post { onEvent(event) } }
        startFailed = error != null
        if (error != null) return
        core.setHidesStrangers(settings.hidesStrangers)
        account = core.restoreSession()
        calls.takeCalls(calls.takesCalls && account != null)
    }

    /** Every part takes the events it needs, so a new screen adds its own state class here. */
    fun onEvent(event: Event) {
        when (event) {
            is Event.Busy -> busy = event.on
            is Event.Status -> showStatus(event.text, event.error)
            is Event.Failed -> showStatus(event.message, true)
            // The sign-in screen says what to do until the core has something to say.
            is Event.AskQuestion, is Event.AskCode, is Event.AskCaptcha -> showStatus("", false)
            is Event.SignedIn -> {
                account = event.account
                screen = Screen.INBOX
                statusIsError = false
            }
            Event.SignedOut -> {
                account = null
                screen = Screen.INBOX
            }
            // On screen the sign-in page says it.
            Event.SessionOver -> if (!visible) notify.sessionOver()
            else -> {}
        }
        inbox.onEvent(event)
        chat.onEvent(event, inbox.conversations)
        pictures.onEvent(event)
        attach.onEvent(event)
        downloads.onEvent(event)
        stickers.onEvent(event)
        signIn.onEvent(event)
        members.onEvent(event)
        profile.onEvent(event)
        settings.onEvent(event)
        friends.onEvent(event)
        calls.onEvent(event)
        notify.onEvent(event, ::isOnScreen)
    }

    fun hideStrangers(on: Boolean) {
        settings.hideStrangers(on)
        core.setHidesStrangers(on)
    }

    fun setVisible(on: Boolean) {
        visible = on
        if (on) lock.returned() else lock.left()
        core.setVisible(on || callVisible)
        if (on) notify.refresh(account != null)
        calls.announce()
    }

    /** `CallActivity` needs the chat connection too, but shows nothing that is under the app lock. */
    fun setCallVisible(on: Boolean) {
        callVisible = on
        core.setVisible(on || visible)
    }

    /** The user sees new messages of this conversation without a notification. */
    private fun isOnScreen(id: Long) = visible && !lock.locked && calls.call == null && when (screen) {
        Screen.INBOX -> true
        Screen.THREAD, Screen.MEMBERS -> chat.open?.id == id
        Screen.ME, Screen.SETTINGS, Screen.FRIENDS -> false
        Screen.PROFILE -> beforeProfile != Screen.ME && chat.open?.id == id
    }

    fun open(next: Screen) {
        settings.openRestore(false) // forgets a typed access code
        screen = next
    }

    fun openTab(tab: Tab) = if (tab == Tab.CONTACTS) openFriends() else open(tab.screen)

    /** `title` is shown until the name is there. */
    fun openProfile(id: Long, title: String) {
        profile.load(id, title)
        beforeProfile = screen
        screen = Screen.PROFILE
    }

    /** Asks Zalo for the friends unless they are held. */
    fun openFriends() {
        if (friends.list == null) friends.load()
        open(Screen.FRIENDS)
    }

    /** Opens the conversation with this friend, or an empty one. Zalo learns of it with the first message. */
    fun openFriend(friend: Friend) {
        // One begun before can hold a first message that is still being sent.
        val there = inbox.conversations.find { it.id == friend.id && !it.isGroup } ?: chat.newChats[friend.id]
        if (there == null && !core.startChat(friend.id)) return
        openThread(
            there ?: Conversation(
                friend.id, isGroup = false, friend.name, preview = "", lastTsMs = 0, unread = false,
                loadsOlder = false, muted = false, messages = emptyList(),
            ).also { chat.newChats[friend.id] = it },
        )
    }

    fun openThread(conversation: Conversation) {
        chat.open(conversation)
        attach.cancel() // picked for another conversation
        stickers.close()
        beforeThread = if (hasTabs) screen else Screen.INBOX
        screen = Screen.THREAD
    }

    /** Marks the conversation as read, on this phone only: Zalo is not told. */
    fun markOpened(id: Long) {
        inbox.change(id) { it.copy(unread = false) }
        core.markOpened(id)
        notify.opened(id)
    }

    /** Sends the text typed into a notification. With `refusal` as the error if the core does not take it. */
    fun reply(threadId: Long, isGroup: Boolean, title: String, text: String, refusal: String) {
        if (account == null) return
        notify.stayForReply()
        if (core.sendText(threadId, isGroup, text)) return notify.replying(threadId, title)
        val refused = Event.SendDone(threadId, text, refusal)
        chat.notSent(refused, title)
        notify.refused(title, refused, ::isOnScreen)
    }

    /** What the Back button does on every screen but the inbox. */
    fun back() {
        screen = when (screen) {
            Screen.PROFILE -> beforeProfile
            Screen.MEMBERS -> Screen.THREAD
            Screen.SETTINGS -> Screen.ME
            Screen.THREAD -> beforeThread
            else -> Screen.INBOX
        }
    }

    private fun showStatus(text: String, error: Boolean) {
        status = text
        statusIsError = error
    }
}
