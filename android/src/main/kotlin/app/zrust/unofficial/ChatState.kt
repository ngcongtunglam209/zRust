package app.zrust.unofficial

import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue

/** A message that was not sent. Its text is back in the draft of its conversation. */
data class SendFailure(val threadId: Long, val title: String, val error: String)

class ChatState(private val core: Core) {
    /** The conversation opened last. It stays even if a load that partly failed leaves it out. */
    var open by mutableStateOf<Conversation?>(null)
        private set
    var olderLoading by mutableStateOf(false)
        private set
    var olderFailed by mutableStateOf(false)
        private set

    /** Zalo has nothing older for the open conversation. */
    var olderDone by mutableStateOf(false)
        private set
    var sending by mutableStateOf(false)
        private set
    var failure by mutableStateOf<SendFailure?>(null)
        private set

    /** Unsent text by conversation, in memory only. */
    private val drafts = HashMap<Long, TextFieldState>()

    fun draft(threadId: Long) = drafts.getOrPut(threadId) { TextFieldState() }

    fun open(conversation: Conversation) {
        open = conversation
        olderFailed = false
        olderDone = false
        if (failure?.threadId != conversation.id) failure = null
    }

    fun loadOlder() {
        val thread = open ?: return
        if (!thread.loadsOlder || olderLoading || olderDone) return
        if (core.loadOlder(thread.id, thread.isGroup)) {
            olderLoading = true
            olderFailed = false
        }
    }

    fun send() {
        val thread = open ?: return
        val draft = draft(thread.id)
        if (core.sendText(thread.id, thread.isGroup, draft.text.toString())) {
            draft.clearText()
            failure = null
        }
    }

    /** `conversations` already has what the event changed in them. */
    fun onEvent(event: Event, conversations: List<Conversation>) {
        open = conversations.find { it.id == open?.id } ?: open
        when (event) {
            is Event.Sending -> sending = true
            is Event.SendDone -> {
                sending = false
                if (event.error != null) {
                    // Back in front of anything typed meanwhile.
                    val draft = draft(event.threadId)
                    draft.setTextAndPlaceCursorAtEnd("${event.text} ${draft.text}".trimEnd())
                    val title = conversations.find { it.id == event.threadId }?.title.orEmpty()
                    failure = SendFailure(event.threadId, title, event.error)
                }
            }
            is Event.Older -> {
                olderLoading = false
                if (event.threadId == open?.id) {
                    olderFailed = event.error != null
                    olderDone = event.error == null && !event.more
                } else {
                    // Another conversation was opened meanwhile and its own request was skipped.
                    loadOlder()
                }
            }
            Event.SignedOut -> {
                open = null
                sending = false
                failure = null
                drafts.clear()
            }
            else -> {}
        }
    }
}

/** A message with what the list needs: a key that no other row has, and the day if it differs from the row before. */
class ChatRow(val message: Message, val key: Any, val day: String)

/** Oldest first, like `messages`. */
fun chatRows(messages: List<Message>, day: (Long) -> String): List<ChatRow> {
    val ids = HashSet<Long>()
    var withoutId = 0
    var lastDay = ""
    return messages.map { message ->
        // A message has the ID 0 until Zalo sends it back, and several can wait for that.
        val key: Any = if (message.id != 0L && ids.add(message.id)) message.id else "no ID ${withoutId++}"
        val thisDay = day(message.tsMs)
        ChatRow(message, key, if (thisDay == lastDay) "" else thisDay).also { lastDay = thisDay }
    }
}
