package app.zrust.unofficial

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class SignInTest {
    private val state = AppState(FakeCore())
    private val signIn = state.signIn
    private val question = Event.AskQuestion("Who?", "", MADE_UP_CHOICES, 2, null)
    private val captcha = Event.AskCaptcha(Pixels(1, 1, ByteArray(4)))

    private fun type() {
        signIn.phone = "0900000000"
        signIn.password = "x"
        signIn.captchaAnswer = "abc"
    }

    @Test
    fun oneStepShowsAtATime() {
        state.onEvent(Event.Status("Signing in...", false))
        state.onEvent(question)
        assertEquals("", state.status)
        assertEquals(MADE_UP_CHOICES.size, signIn.selected.size)
        state.onEvent(Event.ChoicesSelected(MADE_UP_CHOICES.map { true }))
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
    fun secretsDoNotOutliveTheirStep() {
        for (end in listOf(Event.SignedIn("made up"), Event.SignInCancelled, Event.SignedOut)) {
            type()
            state.onEvent(captcha)
            type()
            state.onEvent(end)
            assertEquals("", signIn.password + signIn.captchaAnswer)
            assertNull(signIn.captcha)
        }
        val account = state.accountPage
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
