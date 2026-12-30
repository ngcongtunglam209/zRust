package app.zrust.unofficial

import android.os.Handler
import android.os.HandlerThread
import java.time.ZonedDateTime

fun createCore(): Core = FakeCore()

const val FAKE_ACCOUNT = "a made-up account"

/**
 * Plays the core with made-up data, to try the screens without Zalo. It starts signed in. Log out to
 * reach the sign-in, where any phone number and password lead to a question, then a captcha.
 * A message with "fail" in it is not sent, and "offline" ends the live updates until Refresh.
 */
class FakeCore : Core {
    private val thread by lazy { Handler(HandlerThread("fake core").apply { start() }.looper) }
    private lateinit var emit: (Event) -> Unit
    private var conversations = madeUpConversations(ZonedDateTime.now())
    private var selected = List(MADE_UP_CHOICES.size) { false }
    private var pages = 0

    private fun later(run: () -> Unit) {
        thread.postDelayed(run, 700)
    }

    private fun status(text: String, error: Boolean = false) = emit(Event.Status(text, error))

    /** Busy with a status text, then the result. */
    private fun work(text: String, done: () -> Unit) {
        emit(Event.Busy(true))
        status(text)
        later {
            emit(Event.Busy(false))
            done()
        }
    }

    override fun start(dataDir: String, onEvent: (Event) -> Unit): String? {
        emit = onEvent
        return null
    }

    override fun restoreSession(): String {
        loadMessages()
        return FAKE_ACCOUNT
    }

    override fun setVisible(visible: Boolean) {}

    override fun signIn(phone: String, password: String) {
        if (phone.isBlank() || password.isEmpty()) return status("Enter your phone number and password.", true)
        work("Signing in with your phone and password...") { ask(null) }
    }

    private fun ask(rejection: String?) {
        selected = selected.map { false }
        emit(Event.AskQuestion("Made-up question", "Choose two friends.", MADE_UP_CHOICES, 2, rejection))
    }

    override fun toggleChoice(index: Int) {
        selected = selected.mapIndexed { i, on -> if (i == index) !on else on }
        emit(Event.ChoicesSelected(selected))
    }

    /** The first two choices are the right ones. */
    override fun answerQuestion(phone: String, password: String) {
        val right = selected.withIndex().all { (i, on) -> on == (i < 2) }
        work("Checking the security answer...") {
            if (right) emit(Event.AskCaptcha(madeUpPicture(200, 80))) else ask("That answer is wrong.")
        }
    }

    override fun answerCaptcha(phone: String, password: String, answer: String) =
        work("Checking the captcha...") {
            if (answer.contains("fail")) {
                emit(Event.Failed("Zalo did not accept the captcha."))
            } else {
                emit(Event.SignedIn(FAKE_ACCOUNT))
                loadMessages()
            }
        }

    override fun cancelSignIn() {
        emit(Event.SignInCancelled)
        status("Sign-in cancelled. Enter your phone number and password.")
    }

    override fun logOut(deleteMessages: Boolean) {
        emit(Event.LoggingOut(true))
        later {
            emit(Event.LoggingOut(false))
            emit(Event.SignedOut)
            status("Logged out.")
        }
    }

    override fun loadMessages() = work("Loading messages...") {
        emit(Event.Connected)
        emit(Event.LoadFailed(false))
        emit(Event.Inbox(conversations))
        status("")
    }

    override fun backupNeedsCode() = true

    override fun restoreBackup(code: String) = work("Restoring the backup...") {
        if (code.isBlank()) status("Enter the data access code.", true) else status("Restored 12 made-up messages.")
    }

    override fun markOpened(threadId: Long) = change(threadId) { it.copy(unread = false) }

    private fun change(threadId: Long, change: (Conversation) -> Conversation) {
        conversations = conversations.map { if (it.id == threadId) change(it) else it }
    }

    override fun loadMembers(groupId: Long): Boolean {
        emit(Event.Busy(true))
        later {
            emit(Event.Busy(false))
            emit(Event.Members(MADE_UP_MEMBERS, MADE_UP_MEMBERS.size, 45, hidden = false))
        }
        return true
    }

    /** Three pages, after one failure. */
    override fun loadOlder(threadId: Long, isGroup: Boolean): Boolean {
        later {
            pages += 1
            if (pages % 5 == 1) {
                emit(Event.Older(threadId, emptyList(), more = false, error = "No connection"))
            } else {
                change(threadId) { it.copy(messages = madeUpOlder(it) + it.messages) }
                val messages = conversations.first { it.id == threadId }.messages
                emit(Event.Older(threadId, messages, more = pages % 5 != 4, error = null))
            }
        }
        return true
    }

    override fun sendText(threadId: Long, isGroup: Boolean, text: String): Boolean {
        val sent = text.trim()
        if (sent.isEmpty()) return false
        val message = Message(0, System.currentTimeMillis(), "", sent, "", "", fromMe = true, sending = true)
        emit(Event.Sending(threadId, message))
        later {
            if ("fail" in sent) {
                emit(Event.SendDone(threadId, sent, "Zalo did not confirm the message."))
                return@later
            }
            emit(Event.SendDone(threadId, sent, null))
            change(threadId) {
                val done = message.copy(id = System.nanoTime(), sending = false)
                it.copy(messages = it.messages + done, preview = sent, lastTsMs = message.tsMs)
            }
            conversations = conversations.sortedByDescending { it.lastTsMs }
            emit(Event.Inbox(conversations))
            if ("offline" in sent) emit(Event.LiveDown(true))
        }
        return true
    }

    /** An address with "broken" in it never loads. */
    override fun loadPicture(url: String, maxSize: Int) = later {
        val picture = if ("broken" in url) null else madeUpPicture(maxSize, maxSize * 3 / 4)
        emit(Event.Picture(url, maxSize, picture))
    }
}
