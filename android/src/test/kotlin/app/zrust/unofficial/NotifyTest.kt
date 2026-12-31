package app.zrust.unofficial

import org.junit.Assert.assertEquals
import org.junit.Test

class NotifyTest {
    private fun chat(id: Long, time: Long, unread: Boolean = true) =
        Conversation(id, isGroup = false, "Test", "", time, unread, loadsOlder = false, emptyList())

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
        // Another account.
        notify.onEvent(Event.SignedOut) { false }
        assertEquals(emptyList<Long>(), news(chat(9, 200)))
    }
}
