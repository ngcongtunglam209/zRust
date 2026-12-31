package app.zrust.unofficial

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class ProfileTest {
    private val asked = mutableListOf<Long>()
    private val state = AppState(object : Core by FakeCore() {
        override fun loadProfile(id: Long) {
            asked.add(id)
        }
    })
    private val person = Conversation(7, false, "A", "", 0, false, loadsOlder = false, muted = false, emptyList())

    @Test
    fun aProfileBelongsToThePersonAskedAboutLast() {
        state.onEvent(Event.SignedIn("made up"))
        state.openThread(person)
        state.openProfile(7, "A")
        state.onEvent(Event.Profile(7, null, "No"))
        assertEquals("No", state.profile.error)
        state.profile.retry()
        assertNull(state.profile.error)
        assertEquals("A", state.profile.title)
        state.back()
        assertEquals(Screen.THREAD, state.screen)

        state.open(Screen.MEMBERS)
        state.openProfile(8, "B")
        state.onEvent(Event.Profile(7, Profile("A"), null)) // too late
        assertNull(state.profile.profile)
        state.onEvent(Event.Profile(8, Profile("B"), null))
        assertEquals("B", state.profile.profile?.name)
        state.back()
        assertEquals(Screen.MEMBERS, state.screen)

        state.open(Screen.SETTINGS)
        state.back()
        state.openProfile(OWN_PROFILE, "made up")
        state.back()
        assertEquals(Screen.ME, state.screen)
        assertEquals(listOf(7L, 7L, 8L, 0L), asked)
        state.onEvent(Event.Profile(OWN_PROFILE, Profile("made up"), null))
        state.onEvent(Event.Profile(OWN_PROFILE, null, "No")) // keeps what is there
        assertEquals("made up", state.profile.own?.name)

        state.onEvent(Event.SignedOut)
        assertNull(state.profile.own)
        state.onEvent(Event.Profile(OWN_PROFILE, Profile("made up", phone = "0000"), null)) // of the account before
        assertNull(state.profile.profile)
    }
}
