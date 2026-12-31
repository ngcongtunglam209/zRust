package app.zrust.unofficial

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class CallTest {
    private val asked = mutableListOf<String>()
    private var connected = true
    private var account: String? = "Test"
    private val phone = object : CallPhone {
        override var takesCalls = false
        override fun begin() {
            asked.add("begin")
        }
        override fun ring() {
            asked.add("ring")
        }
        override fun talk() {
            asked.add("talk")
        }
        override fun mute(on: Boolean) {
            asked.add("mute $on")
        }
        override fun loudspeaker(on: Boolean) {
            asked.add("loudspeaker $on")
        }
        override fun end() {
            asked.add("end")
        }
    }
    private val core = object : Core by FakeCore() {
        override fun start(dataDir: String, onEvent: (Event) -> Unit) = null
        override fun restoreSession() = account
        override fun startCall(peer: Long, isGroup: Boolean) = connected.also { asked.add("start $peer $isGroup") }
        override fun acceptCall() {
            asked.add("accept")
        }
        override fun setTakesCalls(on: Boolean) {
            asked.add("take $on")
        }
    }
    private val state = AppState(core, phone = phone)
    private val calls = state.calls

    private fun step(step: CallStep) = state.onEvent(Event.Call(7, outgoing = true, step))

    @Test
    fun leavingTheScreenNeverEndsACall() {
        calls.start(7, allowed = true)
        assertNull(calls.call) // until the core says so
        for (step in listOf(CallStep.CONNECTING, CallStep.RINGING, CallStep.ACTIVE)) {
            step(step)
            calls.close()
            assertEquals(step, calls.call?.step)
        }
        assertEquals(listOf("start 7 false", "begin", "ring", "talk"), asked)
        step(CallStep.THEY_HUNG_UP)
        assertEquals(CallStep.THEY_HUNG_UP, calls.call?.step)
        calls.close()
        assertNull(calls.call)
        step(CallStep.RINGING)
        step(CallStep.HUNG_UP) // the user did it
        assertNull(calls.call)
    }

    @Test
    fun aRefusedCallSaysWhyAndSigningOutForgetsEverything() {
        connected = false
        calls.start(7, allowed = true)
        assertEquals(Event.Call(7, outgoing = true, CallStep.DISCONNECTED), calls.call)
        calls.close()
        assertNull(calls.call)

        assertFalse(calls.takesCalls)
        calls.takeCalls(true)
        assertEquals("take true", asked.last())
        step(CallStep.ACTIVE)
        state.onEvent(Event.SignedOut)
        assertNull(calls.call)
        assertFalse(calls.takesCalls)
        assertEquals(listOf("take false", "end"), asked.takeLast(2))
    }

    @Test
    fun takingCallsIsRememberedUntilTheUserSignsOut() {
        /** What a new process does. */
        fun started() = AppState(core, phone = phone).apply { start("") {} }.calls.takesCalls
        assertFalse(started())
        calls.takeCalls(true)
        asked.clear()
        assertTrue(started())
        assertEquals(listOf("take true"), asked)
        state.onEvent(Event.SignedOut)
        assertFalse(started())
        // Someone else signs in later.
        calls.takeCalls(true)
        account = null
        assertFalse(started())
        account = "Test"
        assertFalse(started())
    }

    @Test
    fun withoutTheMicrophoneNobodyIsCalledAndNoCallIsAccepted() {
        calls.start(7, allowed = false)
        assertEquals(Event.Call(7, outgoing = true, CallStep.FAILED), calls.call)
        assertTrue(calls.needsMicrophone)
        calls.close()

        state.onEvent(Event.Call(7, outgoing = false, CallStep.RINGING)) // without the caller's tone
        assertFalse(calls.needsMicrophone)
        calls.accept(allowed = false)
        assertTrue(calls.needsMicrophone)
        assertEquals(CallStep.RINGING, calls.call?.step)
        assertEquals(emptyList<String>(), asked)
        // The user answered the question about the microphone after a call had come in.
        calls.start(8, allowed = true)
        assertEquals(7L, calls.call?.peer)
        calls.accept(allowed = true)
        assertFalse(calls.needsMicrophone)
        assertEquals(listOf("begin", "accept"), asked)
    }

    @Test
    fun everyEndReleasesThePhoneAndTheNextCallStartsAfresh() {
        for (end in CallStep.entries.filter { it.isOver }) {
            step(CallStep.ACTIVE)
            val since = calls.activeSince
            assertNotNull(since)
            step(CallStep.ACTIVE) // said twice, connected once
            assertEquals(since, calls.activeSince)
            calls.mute(true)
            calls.useLoudspeaker(true)
            assertTrue(calls.muted && calls.loudspeaker)
            step(end)
            assertFalse(calls.muted || calls.loudspeaker)
            assertNull(calls.activeSince)
            assertEquals(listOf("talk", "mute true", "loudspeaker true", "end"), asked)
            asked.clear()
            calls.close()
        }
    }
}
