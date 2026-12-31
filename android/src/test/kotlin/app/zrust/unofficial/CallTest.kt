package app.zrust.unofficial

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Test

class CallTest {
    private val asked = mutableListOf<String>()
    private var connected = true
    private val state = AppState(object : Core by FakeCore() {
        override fun startCall(peer: Long, isGroup: Boolean) = connected.also { asked.add("start $peer $isGroup") }
        override fun hangUp() {
            asked.add("hang up")
        }
        override fun setTakesCalls(on: Boolean) {
            asked.add("take $on")
        }
    })
    private val calls = state.calls

    private fun step(step: CallStep) = state.onEvent(Event.Call(7, outgoing = true, step))

    @Test
    fun leavingTheScreenNeverEndsACall() {
        calls.start(7)
        assertNull(calls.call) // until the core says so
        for (step in listOf(CallStep.CONNECTING, CallStep.RINGING, CallStep.ACTIVE)) {
            step(step)
            calls.close()
            assertEquals(step, calls.call?.step)
        }
        assertEquals(listOf("start 7 false"), asked)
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
        calls.start(7)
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
    }
}
