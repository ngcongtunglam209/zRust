package app.zrust.unofficial

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** The made-up core without its thread, which only Android has. It notes which pictures are wanted. */
class QuietCore : Core by FakeCore() {
    val wanted = mutableListOf<String>()

    override fun loadPicture(url: String, maxSize: Int) {
        wanted += url
    }
}

class SignInTest {
    private val core = QuietCore()
    private val state = AppState(core)
    private val signIn = state.signIn
    private val question = Event.AskQuestion("Who?", "", listOf("a", "", "b", "a").map { Choice("Test", it) }, 2, null)
    private val captcha = Event.AskCaptcha(Pixels(1, 1, ByteArray(4)))

    private fun type() {
        signIn.phone = "0900000000"
        signIn.password = "x"
        signIn.captchaAnswer = "abc"
        signIn.code = "123456"
    }

    @Test
    fun oneStepShowsAtATime() {
        state.onEvent(Event.Status("Signing in...", false))
        state.onEvent(question)
        assertEquals("", state.status)
        assertEquals(4, signIn.selected.size)
        assertEquals(listOf("a", "b"), core.wanted)
        state.onEvent(Event.ChoicesSelected(List(4) { true }))
        state.onEvent(question.copy(rejection = "Wrong."))
        assertTrue(signIn.selected.none { it })

        type()
        state.onEvent(captcha)
        assertNull(signIn.question)
        assertEquals("", signIn.captchaAnswer)
        // A refused answer keeps the captcha and what the next try needs.
        state.onEvent(Event.Failed("No"))
        assertNotNull(signIn.captcha)
        assertEquals("x", signIn.password)
        state.onEvent(question)
        assertNull(signIn.captcha)
    }

    @Test
    fun theWaysStayBelowTheCode() {
        state.onEvent(question)
        state.onEvent(Event.ChoicesSelected(List(4) { it == 1 }))
        type()
        state.onEvent(Event.AskCode("Email", 15))
        assertEquals("", signIn.code)
        // A wrong code keeps the step, and another way keeps the choice that the core also keeps.
        state.onEvent(Event.Failed("No"))
        assertNotNull(signIn.codeStep)
        type()
        signIn.leaveCode()
        assertNull(signIn.codeStep)
        assertEquals("", signIn.code)
        assertEquals(listOf(false, true, false, false), signIn.selected)
        for (next in listOf(question, captcha, Event.SignInCancelled)) {
            state.onEvent(Event.AskCode("Email", 15))
            state.onEvent(next)
            assertNull(signIn.codeStep)
        }
    }

    @Test
    fun secretsDoNotOutliveTheirStep() {
        for (end in listOf(Event.SignedIn("made up"), Event.SignInCancelled, Event.SignedOut)) {
            type()
            state.onEvent(captcha)
            type()
            state.onEvent(end)
            assertEquals("", signIn.password + signIn.captchaAnswer + signIn.code)
            assertNull(signIn.captcha)
        }
        val account = state.settings
        account.openRestore(true)
        account.code = "123456"
        state.onEvent(Event.SignedOut)
        assertEquals("", account.code)
        assertFalse(account.restoreOpen)
    }

    @Test
    fun membersOfTheGroupBeforeDoNotStay() {
        val members = state.members
        state.onEvent(Event.Members(MADE_UP_MEMBERS, 40, 45, false))
        members.loading()
        assertNull(members.list)
        state.onEvent(Event.MembersFailed("No"))
        assertEquals("No", members.error)
        state.onEvent(Event.SignedOut)
        assertNull(members.error)
    }
}
