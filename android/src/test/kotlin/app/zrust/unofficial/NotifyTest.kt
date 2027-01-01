package app.zrust.unofficial

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class NotifyTest {
    private fun chat(id: Long, time: Long, unread: Boolean = true, muted: Boolean = false) =
        Conversation(id, isGroup = false, "Test", "", time, unread, loadsOlder = false, muted, emptyList())

    @Test
    fun onlyNewMessagesOfOthersAreNews() {
        val notify = NotifyState(null)
        fun news(vararg conversations: Conversation) = notify.news(conversations.toList()).map { it.id }
        // What was already there when the app started.
        assertEquals(emptyList<Long>(), news(chat(1, 100), chat(2, 90)))
        assertEquals(emptyList<Long>(), news(chat(1, 100), chat(2, 90)))
        // Older than the newest message elsewhere, but new in its conversation. Only once.
        assertEquals(listOf(2L), news(chat(1, 100), chat(2, 95)))
        assertEquals(emptyList<Long>(), news(chat(1, 100), chat(2, 95)))
        // Read, or answered from another device.
        assertEquals(emptyList<Long>(), news(chat(1, 110, unread = false), chat(2, 95)))
        // The first load missed 3, and 4 is a new contact. 1 is missing for once.
        assertEquals(listOf(4L), news(chat(2, 95), chat(3, 50), chat(4, 120)))
        assertEquals(emptyList<Long>(), news(chat(1, 110), chat(2, 95), chat(3, 50), chat(4, 120)))
        // What came while 2 was muted is no news afterwards either.
        assertEquals(emptyList<Long>(), news(chat(2, 130, muted = true)))
        assertEquals(emptyList<Long>(), news(chat(2, 130)))
        assertEquals(listOf(2L), news(chat(2, 140)))
        // Another account.
        notify.onEvent(Event.SignedOut) { false }
        assertEquals(emptyList<Long>(), news(chat(9, 200)))
    }

    @Test
    fun theFirstLoadAfterAPushBringsNews() {
        val notify = NotifyState(null)
        notify.pushed(100_000)
        assertEquals(listOf(1L), notify.news(listOf(chat(1, 99_000), chat(2, 50_000))).map { it.id })
        notify.pushed(10_000) // the app is running by now
        assertEquals(emptyList<Conversation>(), notify.news(listOf(chat(2, 50_000))))
    }

    @Test
    fun aReplyEndsInItsOwnNotification() {
        val notify = NotifyState(null)
        val sent = Event.SendDone(1, "Chào", null)
        val failed = sent.copy(error = "No")
        fun end(event: Event.SendDone, onScreen: Boolean = false) = notify.replyEnded(event) { onScreen }
        assertNull(end(failed)) // sent from the chat screen
        notify.replying(1, "A")
        assertNull(end(sent.copy(threadId = 2)))
        assertEquals(ReplyEnd("A", removesMessage = true, warns = false), end(sent))
        assertNull(end(sent)) // only once
        notify.replying(1, "A")
        assertEquals(ReplyEnd("A", removesMessage = true, warns = true), end(failed))
        notify.replying(1, "A")
        assertEquals(ReplyEnd("A", removesMessage = true, warns = false), end(failed, onScreen = true))
        // A newer message in the same place has not been seen yet.
        notify.turnOn(true, signedIn = true)
        notify.onEvent(Event.Inbox(listOf(chat(1, 100)))) { false }
        notify.replying(1, "A")
        notify.onEvent(Event.Inbox(listOf(chat(1, 110)))) { false }
        assertEquals(ReplyEnd("A", removesMessage = false, warns = false), end(sent))
        notify.replying(1, "A")
        notify.onEvent(Event.SignedOut) { false }
        assertNull(end(failed))
    }
}
