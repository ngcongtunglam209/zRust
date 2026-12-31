package app.zrust.unofficial

import java.io.File
import java.time.ZonedDateTime
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ChatTest {
    private val calls = mutableListOf<String>()
    private var refuses = false
    private val core = object : Core by FakeCore() {
        override fun sendText(threadId: Long, isGroup: Boolean, text: String, replyTo: Long): Boolean {
            calls.add("send $threadId $text" + if (replyTo == 0L) "" else " to $replyTo")
            return !refuses
        }
        override fun loadOlder(threadId: Long, isGroup: Boolean) = calls.add("older $threadId")
        override fun sendFile(threadId: Long, isGroup: Boolean, path: String, name: String) = calls.add("file $threadId $name")
        override fun recall(threadId: Long, id: Long): Boolean {
            calls.add("recall $threadId $id")
            return !refuses
        }
        override fun react(threadId: Long, id: Long, emoji: String, on: Boolean): Boolean {
            calls.add("react $threadId $id $emoji $on")
            return !refuses
        }
        override fun loadStickerPacks() {
            calls.add("packs")
        }
        override fun loadStickerPack(pack: Int) = calls.add("pack $pack")
        override fun loadPicture(url: String, maxSize: Int) {
            calls.add("picture $url $maxSize")
        }
    }
    private val state = AppState(core)
    private val chat = state.chat

    private fun message(id: Long) = Message(id, 1000 + id, "", "Tin $id", "", "", false, false)
    private fun thread(id: Long) =
        Conversation(id, true, "Nhóm $id", "", 0, false, loadsOlder = true, muted = false, messages = listOf(message(5)))
    private val sending = Message(0, 2000, "", "Chào", "", "", fromMe = true, sending = true)

    init {
        state.onEvent(Event.SignedIn("made up"))
        state.onEvent(Event.Inbox(listOf(thread(1), thread(2))))
        state.openThread(state.inbox.conversations[0])
    }

    private fun send() {
        chat.draft(1).edit { replace(0, length, "Chào") }
        chat.send()
        state.onEvent(Event.Sending(1, sending))
        assertEquals("", chat.draft(1).text.toString())
        assertTrue(chat.sending)
        assertEquals(sending, chat.open!!.messages.last())
    }

    @Test
    fun aRefusedMessageGoesBackToItsOwnDraft() {
        send()
        state.openThread(state.inbox.conversations[1])
        chat.draft(1).edit { append("tiếp") }
        chat.draft(2).edit { append("khác") }
        state.onEvent(Event.SendDone(1, "Chào", "No"))
        assertEquals("Chào tiếp", chat.draft(1).text.toString())
        assertEquals(9, chat.draft(1).selection.start)
        assertEquals("khác", chat.draft(2).text.toString())
        assertEquals(SendFailure(1, "Nhóm 1", "No"), chat.failure)
        assertEquals(listOf(message(5)), state.inbox.conversations[0].messages)
        assertFalse(chat.sending)
        assertEquals(listOf("send 1 Chào"), calls) // never again by itself
        state.openThread(state.inbox.conversations[0])
        assertEquals("No", chat.failure?.error)
        state.onEvent(Event.SignedOut)
        assertEquals("", chat.draft(1).text.toString())
        assertNull(chat.failure)
    }

    @Test
    fun aReplyThatIsNotSentIsKeptInItsOwnDraft() {
        fun reply(text: String) = state.reply(2, true, "Nhóm 2", text, refusal = "Busy")
        chat.draft(2).edit { append("nháp") }
        reply("một")
        assertEquals("nháp", chat.draft(2).text.toString())
        refuses = true
        reply("hai")
        assertEquals("hai nháp", chat.draft(2).text.toString())
        assertEquals(SendFailure(2, "Nhóm 2", "Busy"), chat.failure)
        state.onEvent(Event.SendDone(2, "một", "No"))
        assertEquals("một hai nháp", chat.draft(2).text.toString())
        assertEquals("No", chat.failure?.error)
        assertEquals("", chat.draft(1).text.toString()) // the open conversation
        state.onEvent(Event.SignedOut)
        reply("ba")
        assertEquals("", chat.draft(2).text.toString())
        assertEquals(listOf("send 2 một", "send 2 hai"), calls) // never again by itself
    }

    @Test
    fun aReplyKeepsItsTargetUntilItIsSentOrTheTargetIsRecalled() {
        fun show(vararg shown: Message) = state.onEvent(Event.Inbox(listOf(thread(1).copy(messages = shown.toList()), thread(2))))
        val first = message(5).copy(canReply = true)
        val second = message(6).copy(canReply = true)
        show(first, second)
        chat.reply(first)
        send()
        assertNull(chat.replyTo)
        state.onEvent(Event.SendDone(1, "Chào", "No"))
        assertEquals(first, chat.replyTo)
        state.openThread(state.inbox.conversations[1])
        assertNull(chat.replyTo)
        state.openThread(state.inbox.conversations[0])

        send()
        chat.reply(second)
        state.onEvent(Event.SendDone(1, "Chào", "No"))
        assertEquals(second, chat.replyTo) // chosen meanwhile
        show(first, message(6).copy(text = "Message recalled"))
        assertNull(chat.replyTo)
        send()
        state.onEvent(Event.SendDone(1, "Chào", null))
        assertNull(chat.replyTo)
        chat.reply(first)
        chat.reply(null)
        assertNull(chat.replyTo)
        assertEquals(listOf("send 1 Chào to 5", "send 1 Chào to 5", "send 1 Chào"), calls)
    }

    @Test
    fun aRecallThatFailsIsReportedOnceAndChangesNothing() {
        refuses = true
        chat.recall(message(5))
        assertFalse(chat.isBusy)
        refuses = false
        chat.draft(1).edit { append("nháp") }
        chat.recall(message(5))
        assertTrue(chat.isBusy && !chat.sending)
        state.onEvent(Event.ChangeDone(1, "No"))
        assertFalse(chat.isBusy)
        assertEquals(SendFailure(1, "Nhóm 1", "No"), chat.failure)
        assertEquals(listOf(message(5)), chat.open!!.messages)
        assertEquals("nháp", chat.draft(1).text.toString())
        chat.recall(message(5)) // the user tries again
        assertNull(chat.failure)
        state.onEvent(Event.ChangeDone(1, null))
        assertNull(chat.failure)
        assertEquals(List(3) { "recall 1 5" }, calls)
    }

    @Test
    fun aReactionIsAskedForOnceAndItsFailureIsShown() {
        refuses = true
        chat.react(message(5), "👍", true)
        assertFalse(chat.isBusy)
        refuses = false
        chat.react(message(5), "👍", false)
        assertTrue(chat.isBusy && chat.recalling == null)
        state.onEvent(Event.ChangeDone(1, "No"))
        assertFalse(chat.isBusy)
        assertEquals(SendFailure(1, "Nhóm 1", "No"), chat.failure)
        assertEquals(listOf("react 1 5 👍 true", "react 1 5 👍 false"), calls)
    }

    @Test
    fun aFileGoesOnceAndItsCopyIsDeleted() {
        val copy = File.createTempFile("picked", null)
        chat.draft(1).edit { append("nháp") }
        state.attach.finish(Picked.Document(copy, "a.pdf"))
        assertTrue(chat.send(state.attach.picked!!))
        state.attach.sent()
        state.onEvent(Event.Sending(1, sending.copy(text = "[File]")))
        state.onEvent(Event.UploadProgress(1, 3))
        assertEquals(33, chat.uploaded)
        state.onEvent(Event.UploadProgress(3, 3))
        assertNull(chat.uploaded)
        assertTrue(copy.exists())
        state.onEvent(Event.SendDone(1, "", "No"))
        assertFalse(copy.exists())
        assertEquals("nháp", chat.draft(1).text.toString())
        assertEquals("No", chat.failure?.error)
        assertEquals(listOf("file 1 a.pdf"), calls) // never again by itself
    }

    @Test
    fun aPickedFileIsNotCarriedToAnotherConversation() {
        val copy = File.createTempFile("picked", null)
        state.attach.finish(Picked.Document(copy, "a.pdf"))
        state.openThread(state.inbox.conversations[1])
        assertNull(state.attach.picked)
        assertFalse(copy.exists())
    }

    @Test
    fun stickerPacksAreAskedForOnce() {
        val stickers = state.stickers
        repeat(3) { stickers.toggle() }
        state.onEvent(Event.StickerPacks(listOf(5, 0), null))
        stickers.choose(5) // still loading
        state.onEvent(Event.StickerPack(5, "", emptyList(), "No"))
        stickers.choose(5) // tries again
        state.onEvent(Event.StickerPack(5, "Bộ", listOf(Sticker(1, 5, 2, "")), null))
        stickers.choose(5)
        assertEquals("Bộ", stickers[5]?.name)
        assertEquals(listOf("packs", "pack 5", "pack 5"), calls)
        state.onEvent(Event.SignedOut)
        state.onEvent(Event.StickerPacks(listOf(5), null)) // of the account before
        assertNull(stickers.packs)
    }

    @Test
    fun aConfirmedMessageStays() {
        send()
        state.onEvent(Event.SendDone(1, "Chào", null))
        assertFalse(chat.open!!.messages.last().sending)
        assertEquals("", chat.draft(1).text.toString())
        assertNull(chat.failure)
    }

    @Test
    fun olderMessagesStopWhenZaloHasNoMore() {
        chat.loadOlder()
        chat.loadOlder() // one at a time
        state.openThread(state.inbox.conversations[1])
        state.onEvent(Event.Older(1, listOf(message(4), message(5)), more = true, error = null))
        assertEquals(2, state.inbox.conversations[0].messages.size)
        assertEquals(1, chat.open!!.messages.size)
        assertEquals(listOf("older 1", "older 2"), calls)
        state.onEvent(Event.Older(2, emptyList(), more = false, error = "No"))
        assertTrue(chat.olderFailed)
        assertEquals(1, chat.open!!.messages.size)
        chat.loadOlder()
        state.onEvent(Event.Older(2, listOf(message(5)), more = false, error = null))
        assertTrue(chat.olderDone)
        chat.loadOlder()
        assertEquals(3, calls.size)
    }

    @Test
    fun picturesAreAskedForOnceAndTheOldestGoes() {
        val pictures = state.pictures
        repeat(2) { pictures.show("a") }
        pictures.show("b")
        state.onEvent(Event.Picture("a", 640, null))
        assertEquals(Picture.Failed, pictures["a"])
        state.onEvent(Event.Connected)
        assertNull(pictures["a"])
        repeat(39) { pictures.show("$it") }
        pictures.show("b") // on screen again
        pictures.show("last")
        assertEquals(Picture.Loading, pictures["b"])
        assertNull(pictures["0"])
        assertEquals(2 + 39 + 1, calls.size)
    }

    @Test
    fun severalMessagesOfOnePersonAreOneGroup() {
        fun from(sender: String, fromMe: Boolean = false) = message(1).copy(sender = sender, fromMe = fromMe)
        val messages = listOf(
            from("An"), from("An"), from("Binh"), from("", fromMe = true), from("", fromMe = true),
            from(UNKNOWN_CONTACT), from(UNKNOWN_CONTACT), from("An"), from("An").copy(tsMs = 5000),
        )
        val rows = chatRows(messages) { if (it < 5000) "A" else "B" }
        assertEquals(listOf(true, false, true, true, false, true, true, true, true), rows.map { it.first })
    }

    @Test
    fun rowsHaveTheirOwnKeysAndEachDayOnce() {
        val rows = chatRows(listOf(message(0), message(7), message(7), message(0), message(9))) { if (it < 1009) "A" else "B" }
        assertEquals(5, rows.map { it.key }.toSet().size)
        assertEquals(listOf("A", "", "", "", "B"), rows.map { it.day })
        val now = ZonedDateTime.parse("2030-03-01T00:30:00+07:00")
        fun day(time: String) = dayLabel(ZonedDateTime.parse(time).toInstant().toEpochMilli(), now, "Today", "Yesterday")
        assertEquals("Today", day("2030-03-01T00:05:00+07:00"))
        assertEquals("Yesterday", day("2030-02-28T23:59:00+07:00"))
        assertEquals("27/02/2030", day("2030-02-27T23:59:00+07:00"))
        assertEquals("", dayLabel(0, now, "Today", "Yesterday"))
    }
}
