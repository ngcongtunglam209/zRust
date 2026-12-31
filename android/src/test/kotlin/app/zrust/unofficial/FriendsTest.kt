package app.zrust.unofficial

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class FriendsTest {
    private val calls = mutableListOf<String>()
    private val state = AppState(object : Core by FakeCore() {
        override fun loadFriends() {
            calls.add("load")
        }
        override fun loadProfile(id: Long) {}
        override fun setHidesStrangers(on: Boolean) {
            calls.add("hide $on")
        }
        override fun startChat(id: Long) = calls.add("start $id")
        override fun sendText(threadId: Long, isGroup: Boolean, text: String, replyTo: Long) =
            calls.add("send $threadId $isGroup $text")
    })
    private val chat = state.chat
    private val an = Friend(7, "An Thử", "")
    private val binh = Friend(8, "Bình Thử", "")
    private val sending = Message(0, 2000, "", "Chào", "", "", fromMe = true, sending = true)

    private fun thread(id: Long, isGroup: Boolean) =
        Conversation(id, isGroup, "Có sẵn", "", 0, false, loadsOlder = isGroup, muted = false, messages = emptyList())

    private fun send() {
        chat.draft(7).edit { replace(0, length, "Chào") }
        chat.send()
        state.onEvent(Event.Sending(7, sending))
    }

    init {
        state.onEvent(Event.SignedIn("made up"))
        state.onEvent(Event.Inbox(listOf(thread(7, isGroup = true), thread(8, isGroup = false))))
    }

    @Test
    fun aTabOpensItsScreenAndLeavingTheSettingsForgetsTheAccessCode() {
        for (tab in Tab.entries) {
            state.openTab(tab)
            assertEquals(tab.screen, state.screen)
        }
        assertEquals(listOf("load"), calls)
        state.settings.openRestore(true)
        state.settings.code = "123456"
        state.openTab(Tab.MESSAGES)
        assertTrue(!state.settings.restoreOpen && state.settings.code.isEmpty())
    }

    @Test
    fun theListIsAskedForOnlyByTheUserAndSurvivesAFailure() {
        val friends = state.friends
        assertEquals(emptyList<String>(), calls)
        state.openFriends()
        friends.load() // still loading
        assertEquals(listOf("load"), calls)
        state.onEvent(Event.Friends(emptyList(), "No"))
        assertNull(friends.list)
        assertEquals("No", friends.error)
        friends.load()
        assertTrue(friends.loading && friends.error == null)
        state.onEvent(Event.Friends(listOf(an), null))
        state.back()
        state.onEvent(Event.Connected)
        state.openFriends()
        assertEquals(listOf("load", "load"), calls)
        friends.load()
        state.onEvent(Event.Friends(emptyList(), "No"))
        assertEquals(listOf(an), friends.list)
        friends.load()
        state.onEvent(Event.SignedOut)
        assertTrue(friends.list == null && friends.error == null && !friends.loading)
    }

    @Test
    fun hidingStrangersIsRememberedAndTheCoreKnowsItBeforeItLoads() {
        var saved = false
        fun started() = object : Core by state.core {
            override fun start(dataDir: String, onEvent: (Event) -> Unit) = null
            override fun restoreSession() = null.also { calls.add("restore") }
            override fun setTakesCalls(on: Boolean) {}
        }.let { core -> AppState(core, settings = SettingsState(saved) { saved = it }).apply { start("") {} } }
        started().hideStrangers(true)
        assertTrue(started().settings.hidesStrangers)
        assertEquals(listOf("hide false", "restore", "hide true", "hide true", "restore"), calls)
    }

    @Test
    fun aFriendOpensTheirOwnConversationOrAnEmptyOne() {
        state.openFriend(binh)
        assertEquals("Có sẵn", chat.open?.title)
        assertEquals(emptyList<String>(), calls)
        state.openFriend(an) // the group with the same ID is another conversation
        assertEquals(Screen.THREAD, state.screen)
        assertEquals("An Thử", chat.open?.title)
        assertFalse(chat.open!!.isGroup || chat.open!!.loadsOlder)
        assertEquals(listOf("start 7"), calls)
    }

    @Test
    fun aConversationLeadsBackToTheTabItWasOpenedFrom() {
        for (tab in Tab.entries) {
            state.openTab(tab)
            state.openFriend(binh)
            state.openProfile(8, "Bình Thử")
            repeat(2) { state.back() }
            assertEquals(tab.screen, state.screen)
        }
        state.openTab(Tab.CONTACTS)
        state.openFriend(binh)
        state.openFriend(an) // from a conversation, as a notification does
        state.back()
        assertEquals(Screen.INBOX, state.screen)
    }

    @Test
    fun theFirstMessageShowsBeforeTheInboxHasItsConversation() {
        state.onEvent(Event.Inbox(listOf(thread(8, isGroup = false))))
        state.openFriend(an)
        send()
        assertEquals(listOf(sending), chat.open?.messages)
        state.back()
        state.openFriend(an) // the same one, with what is being sent
        assertEquals(listOf(sending), chat.open?.messages)

        state.openFriend(binh)
        state.openFriend(an) // also after another chat
        assertEquals(listOf(sending), chat.open?.messages)
        state.openFriend(binh)
        state.onEvent(Event.SendDone(7, "Chào", "No"))
        assertEquals(SendFailure(7, "An Thử", "No"), chat.failure)
        assertEquals("Chào", chat.draft(7).text.toString())
        assertEquals(emptyList<Message>(), chat.open?.messages)

        state.openFriend(an)
        assertEquals("No", chat.failure?.error)
        send()
        state.onEvent(Event.SendDone(7, "Chào", "No"))
        assertEquals(emptyList<Message>(), chat.open?.messages)
        assertEquals("Chào", chat.draft(7).text.toString())
        send()
        state.onEvent(Event.SendDone(7, "Chào", null))
        assertEquals(listOf(false), chat.open?.messages?.map { it.sending })
        assertEquals("", chat.draft(7).text.toString())
        assertEquals(1, state.inbox.conversations.size) // the core adds it
        assertEquals(List(3) { "send 7 false Chào" }, calls.filter { it.startsWith("send") }) // never by itself
    }
}
