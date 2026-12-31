package app.zrust.unofficial

import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue

/** A message that was not sent, or not recalled. If it was unsent text, that is back in the draft of its conversation. */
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

    /** The ID of the message being recalled. */
    var recalling by mutableStateOf<Long?>(null)
        private set

    /** The core takes one of these at a time. */
    val isBusy get() = sending || recalling != null

    /** How much of a photo, video or file is uploaded, in percent. Null before and after that. */
    var uploaded by mutableStateOf<Int?>(null)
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

    /** Returns whether the core took it. */
    fun send(picked: Picked): Boolean {
        val thread = open ?: return false
        val path = picked.file.path
        return started(when (picked) {
            is Picked.Photo -> core.sendPhoto(thread.id, thread.isGroup, path)
            is Picked.Document -> core.sendFile(thread.id, thread.isGroup, path, picked.name)
            is Picked.Video -> core.sendVideo(
                thread.id, thread.isGroup, path, picked.poster.path,
                picked.preview.width, picked.preview.height, picked.durationMs,
            )
        })
    }

    /** Returns whether the core took it. */
    fun send(sticker: Sticker): Boolean {
        val thread = open ?: return false
        return started(core.sendSticker(thread.id, thread.isGroup, sticker.id, sticker.pack, sticker.kind))
    }

    /** Call only after the user agreed. */
    fun recall(message: Message) {
        val thread = open ?: return
        if (started(core.recall(thread.id, message.id))) recalling = message.id
    }

    private fun started(taken: Boolean): Boolean {
        if (taken) failure = null
        return taken
    }

    /** Puts the text back in front of anything typed meanwhile, unless Zalo confirmed the message. */
    fun notSent(event: Event.SendDone, title: String) {
        if (event.error == null) return
        val draft = draft(event.threadId)
        if (event.text.isNotEmpty()) draft.setTextAndPlaceCursorAtEnd("${event.text} ${draft.text}".trimEnd())
        failure = SendFailure(event.threadId, title, event.error)
    }

    /** `conversations` already has what the event changed in them. */
    fun onEvent(event: Event, conversations: List<Conversation>) {
        open = conversations.find { it.id == open?.id } ?: open
        when (event) {
            is Event.Sending -> sending = true
            is Event.UploadProgress ->
                uploaded = if (event.sent < event.total) (event.sent * 100 / event.total).toInt() else null
            is Event.SendDone -> {
                sending = false
                uploaded = null
                notSent(event, conversations.find { it.id == event.threadId }?.title.orEmpty())
            }
            is Event.RecallDone -> {
                recalling = null
                if (event.error != null) {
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
                recalling = null
                uploaded = null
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
