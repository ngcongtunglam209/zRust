package app.zrust.unofficial

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class EventTest {
    private val pixels = ByteArray(8)

    /** The events that `src/events.rs` writes, one of each. */
    private val events = javaClass.getResource("/events.jsonl")!!.readText().lines()
        .filter { it.isNotEmpty() }.map { readEvent(it, pixels) }

    private inline fun <reified T : Event> all() = events.filterIsInstance<T>()

    @Test
    fun readsEveryEventOfTheCore() {
        // Two of these come twice, as a success and as a failure.
        assertEquals(Event::class.java.classes.filter { it.interfaces.contains(Event::class.java) }.toSet(),
            events.map { it.javaClass }.toSet())

        val hello = Message(5, 1_900_000_000_123, "Trần Ví Dụ", "Xin chào", "https://example.com/a?b=1", "", false, false)
        val sending = hello.copy(id = 0, text = "Đang gửi", sending = true)
        val conversation = Conversation(
            id = 9_007_199_254_740_993,
            isGroup = true,
            title = "Nhóm thử 👋🏽",
            preview = "Dòng 1\nDòng 2",
            lastTsMs = 1_900_000_000_123,
            unread = true,
            loadsOlder = true,
            messages = listOf(hello, sending),
        )
        assertEquals(listOf(Event.Inbox(listOf(conversation))), all<Event.Inbox>())
        assertEquals(listOf(Event.Sending(7, sending)), all<Event.Sending>())
        assertEquals(
            listOf(Event.SendDone(7, "Đã gửi", null), Event.SendDone(7, "Chưa gửi", "No")),
            all<Event.SendDone>(),
        )
        assertEquals(
            listOf(
                Event.Older(7, listOf(hello.copy(id = 4, text = "Cũ")), true, null),
                Event.Older(7, emptyList(), false, "No"),
            ),
            all<Event.Older>(),
        )
        val choice = Choice("Bạn thử \"1\"", "https://example.com/1.jpg")
        assertEquals(
            listOf(Event.AskQuestion("Ai là bạn?", "Chọn 1", listOf(choice), 1, null)),
            all<Event.AskQuestion>(),
        )
        assertEquals(listOf(Event.ChoicesSelected(listOf(true, false))), all<Event.ChoicesSelected>())
        assertEquals(
            listOf(Event.Members(listOf(Member(3, "Lê Giả Định", "Owner")), 1, 30, true)),
            all<Event.Members>(),
        )
        val (loaded, failed) = all<Event.Picture>()
        assertEquals(listOf(1, 2, 640), listOf(loaded.picture!!.width, loaded.picture.height, loaded.maxSize))
        assertNull(failed.picture)
    }

    @Test
    fun signingOutLeavesNothingOnTheScreen() {
        val state = AppState(QuietCore())
        events.forEach(state::onEvent)
        state.onEvent(Event.SignedIn("made up"))
        state.onEvent(all<Event.Inbox>().single())
        state.onEvent(Event.LoadFailed(true))
        state.openThread(9_007_199_254_740_993)
        assertEquals("Nhóm thử 👋🏽", state.thread?.title)
        state.onEvent(Event.SignedOut)
        assertNull(state.account)
        assertNull(state.thread)
        assertTrue(state.inbox.conversations.isEmpty())
        assertEquals(false, state.inbox.loadFailed)
        assertEquals(Screen.INBOX, state.screen)
    }
}
