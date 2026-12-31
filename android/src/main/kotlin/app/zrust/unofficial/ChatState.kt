package app.zrust.unofficial

import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue

/** A message that was not sent, or not changed. If it was unsent text, that is back in the draft of its conversation. */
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

    /** The ID of the message that gets the user's reaction, or loses it. */
    var reacting by mutableStateOf<Long?>(null)
        private set

    /** The core takes one of these at a time. */
    val isBusy get() = sending || recalling != null || reacting != null

    /** How much of a photo, video or file is uploaded, in percent. Null before and after that. */
    var uploaded by mutableStateOf<Int?>(null)
        private set
    var failure by mutableStateOf<SendFailure?>(null)
        private set

    /** Unsent text by conversation, in memory only. */
    private val drafts = HashMap<Long, TextFieldState>()

    /** The chats begun from the friends list. The inbox has one only after its first message is confirmed. */
    val newChats = HashMap<Long, Conversation>()

    /** The ID of the message that the draft replies to, by conversation. */
    private val replies = mutableStateMapOf<Long, Long>()

    /** The one that the text being sent replies to. */
    private var replying: Long? = null

    fun draft(threadId: Long) = drafts.getOrPut(threadId) { TextFieldState() }

    fun open(conversation: Conversation) {
        open = conversation
        olderFailed = false
        olderDone = false
        if (failure?.threadId != conversation.id) failure = null
    }

    /** What the draft of the open conversation replies to. Null as well once that is recalled. */
    val replyTo get() = open?.run { messages.find { it.id == replies[id] && it.canReply } }

    fun reply(message: Message?) {
        val thread = open ?: return
        if (message == null) replies.remove(thread.id) else replies[thread.id] = message.id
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
        val original = replyTo?.id
        if (core.sendText(thread.id, thread.isGroup, draft.text.toString(), original ?: 0)) {
            draft.clearText()
            replies.remove(thread.id)
            replying = original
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

    fun react(message: Message, emoji: String, on: Boolean) {
        val thread = open ?: return
        if (started(core.react(thread.id, message.id, emoji, on))) reacting = message.id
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
        open = conversations.find { it.id == open?.id } ?: open?.after(event)
        newChats.replaceAll { _, chat -> chat.after(event) }
        when (event) {
            is Event.Sending -> sending = true
            is Event.UploadProgress ->
                uploaded = if (event.sent < event.total) (event.sent * 100 / event.total).toInt() else null
            is Event.SendDone -> {
                sending = false
                uploaded = null
                // Unless the user chose another message meanwhile.
                if (event.error != null) replying?.let { replies.putIfAbsent(event.threadId, it) }
                replying = null
                notSent(event, (conversations.find { it.id == event.threadId } ?: newChats[event.threadId])?.title.orEmpty())
            }
            is Event.ChangeDone -> {
                recalling = null
                reacting = null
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
                reacting = null
                uploaded = null
                failure = null
                drafts.clear()
                newChats.clear()
                replies.clear()
                replying = null
            }
            else -> {}
        }
    }
}

/**
 * A message with what the list needs: a key that no other row has, the day if it differs from the row
 * before, and whether it is the first of several from the same person.
 */
class ChatRow(val message: Message, val key: Any, val day: String, val first: Boolean)

/** Oldest first, like `messages`. */
fun chatRows(messages: List<Message>, day: (Long) -> String): List<ChatRow> {
    val ids = HashSet<Long>()
    var withoutId = 0
    var lastDay = ""
    var last: Message? = null
    return messages.map { message ->
        // A message has the ID 0 until Zalo sends it back, and several can wait for that.
        val key: Any = if (message.id != 0L && ids.add(message.id)) message.id else "no ID ${withoutId++}"
        val thisDay = day(message.tsMs)
        // Several people can be "Unknown contact".
        val first = thisDay != lastDay || message.sender == UNKNOWN_CONTACT ||
            last?.let { it.fromMe == message.fromMe && it.sender == message.sender } != true
        ChatRow(message, key, if (thisDay == lastDay) "" else thisDay, first).also {
            lastDay = thisDay
            last = message
        }
    }
}
