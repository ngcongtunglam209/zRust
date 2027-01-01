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
        // Some of these come twice, as a success and as a failure.
        assertEquals(Event::class.java.classes.filter { it.interfaces.contains(Event::class.java) }.toSet(),
            events.map { it.javaClass }.toSet())

        val hello = Message(5, 1_900_000_000_123, "Trần Ví Dụ", "Xin chào", "https://example.com/a?b=1", "", false, false, canRecall = true, canReply = true, avatar = "https://example.com/s.jpg")
        val sending = hello.copy(id = 0, text = "Đang gửi", sending = true, canRecall = false, canReply = false)
        val quote = Quote("An Ví Dụ", "[Photo]", fromMe = true)
        val file = FileInfo("Bản thảo.pdf", 5_000_000_000, video = false)
        val card = Card(
            listOf(CardItem("Đơn thử", "Dòng 1\nDòng 2", "https://example.com/h.jpg", "https://example.com/h")),
            listOf(CardItem("Xem", reply = "#xem")),
        )
        val conversation = Conversation(
            id = 9_007_199_254_740_993,
            isGroup = true,
            title = "Nhóm thử 👋🏽",
            preview = "Dòng 1\nDòng 2",
            lastTsMs = 1_900_000_000_123,
            unread = true,
            loadsOlder = true,
            muted = true,
            messages = listOf(hello, sending, hello.copy(id = 6, text = "[File]", file = file, canRecall = false, canReply = false, quote = quote, reactions = listOf(Reaction("❤️", 2, mine = true))),
                hello.copy(id = 7, text = "Đơn thử", card = card, canRecall = false, canReply = false)),
            avatar = "https://example.com/g.jpg",
        )
        assertEquals(listOf(Event.Inbox(listOf(conversation))), all<Event.Inbox>())
        assertEquals(listOf(Event.Sending(7, sending)), all<Event.Sending>())
        assertEquals(
            listOf(Event.SendDone(7, "Đã gửi", null), Event.SendDone(7, "Chưa gửi", "No")),
            all<Event.SendDone>(),
        )
        assertEquals(listOf(Event.ChangeDone(7, null), Event.ChangeDone(7, "No")), all<Event.ChangeDone>())
        assertEquals(
            listOf(
                Event.Older(7, listOf(hello.copy(id = 4, text = "Cũ", canRecall = false, canReply = false)), true, null),
                Event.Older(7, emptyList(), false, "No"),
            ),
            all<Event.Older>(),
        )
        assertEquals(listOf(Event.UploadProgress(2_097_152, 5_000_000_000)), all<Event.UploadProgress>())
        assertEquals(
            listOf(Event.DownloadProgress(7, 6, 8, 262_144, 5_000_000_000)),
            all<Event.DownloadProgress>(),
        )
        assertEquals(
            listOf(
                Event.DownloadDone(7, 6, 8, "/cache/downloads/1", "Bản thảo.pdf", null),
                Event.DownloadDone(7, 6, 8, null, null, "No"),
            ),
            all<Event.DownloadDone>(),
        )
        assertEquals(
            listOf(Event.StickerPacks(listOf(50, 0), null), Event.StickerPacks(listOf(0), "No")),
            all<Event.StickerPacks>(),
        )
        val sticker = Sticker(900, 50, 7, "https://zalo-api.zadn.vn/api/emoticon/sticker/webpc?eid=900&size=130")
        assertEquals(
            listOf(Event.StickerPack(50, "Bộ thử", listOf(sticker), null), Event.StickerPack(50, "", emptyList(), "No")),
            all<Event.StickerPack>(),
        )
        val choice = Choice("Bạn thử \"1\"", "https://example.com/1.jpg")
        assertEquals(
            listOf(Event.AskQuestion("Ai là bạn?", "Chọn 1", listOf(choice), 1, null)),
            all<Event.AskQuestion>(),
        )
        assertEquals(listOf("Email\na***@***.com" to 15), all<Event.AskCode>().map { it.way to it.waitMinutes })
        assertEquals(1, all<Event.SessionOver>().size)
        assertEquals(listOf(Event.ChoicesSelected(listOf(true, false))), all<Event.ChoicesSelected>())
        assertEquals(
            listOf(Event.Members(listOf(Member(3, "Lê Giả Định", "Owner", "https://example.com/m3.jpg")), 1, 30, true)),
            all<Event.Members>(),
        )
        val profile = Profile(
            "Bạn Thử", "banthu", "Dòng 1\nDòng 2", "Female", "12/08", "0000",
            "https://example.com/a.jpg", "https://example.com/c.jpg", official = true, business = false,
        )
        assertEquals(
            listOf(Event.Profile(9_007_199_254_740_993, profile, null), Event.Profile(0, null, "No")),
            all<Event.Profile>(),
        )
        val friend = Friend(9_007_199_254_740_993, "Bạn Thử", "https://example.com/a.jpg")
        assertEquals(listOf(Event.Friends(listOf(friend), null), Event.Friends(emptyList(), "No")), all<Event.Friends>())
        assertEquals(
            listOf(Event.Call(9_007_199_254_740_993, true, CallStep.RINGING), Event.Call(7, false, CallStep.FAILED, "No")),
            all<Event.Call>(),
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
        state.openThread(state.inbox.conversations.single())
        state.onEvent(Event.SignedOut)
        assertNull(state.account)
        assertNull(state.chat.open)
        assertTrue(state.inbox.conversations.isEmpty())
        assertEquals(false, state.inbox.loadFailed)
        assertNull(state.calls.call)
        assertEquals(Screen.INBOX, state.screen)
    }
}
