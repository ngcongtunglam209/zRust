package app.zrust.unofficial

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class LockTest {
    private var time = 0L
    private var saved = false

    /** What a new process starts with. */
    private fun start() = LockState(saved, { saved = it }, { time })

    private fun LockState.check(passed: Boolean) {
        assertTrue(due)
        asked(possible = true)
        assertFalse(due)
        answered(passed)
    }

    private fun LockState.away(ms: Long) {
        left()
        time += ms
        returned()
    }

    @Test
    fun theSwitchChangesOnlyAfterTheCheck() {
        val lock = start()
        lock.away(LOCK_AFTER_MS)
        assertFalse(lock.locked || lock.due)
        lock.ask(true)
        lock.check(passed = false)
        assertFalse(lock.on || saved)
        lock.ask(true)
        lock.asked(possible = false) // no screen lock
        assertTrue(lock.impossible)
        assertFalse(lock.on || lock.due)
        lock.ask() // the refused change must not come with a later check
        lock.check(passed = true)
        assertFalse(lock.on || lock.impossible)
        lock.ask(true)
        lock.check(passed = true)
        assertTrue(lock.on && saved)
        assertFalse(lock.locked)
        lock.ask(false)
        lock.check(passed = false)
        assertTrue(lock.on && saved)
        lock.ask(false)
        lock.check(passed = true)
        assertFalse(lock.on || saved || start().locked)
    }

    @Test
    fun itLocksAtTheStartAndAfterTimeAway() {
        saved = true
        val lock = start()
        assertTrue(lock.locked)
        lock.returned() // the first time on screen
        lock.check(passed = false)
        assertTrue(lock.locked)
        lock.returned() // the phone was turned: no new question
        assertFalse(lock.due)
        lock.away(1000)
        lock.check(passed = true)
        assertFalse(lock.locked)

        lock.away(LOCK_AFTER_MS - 1)
        assertFalse(lock.locked || lock.due)
        lock.away(LOCK_AFTER_MS)
        assertTrue(lock.locked)
        lock.check(passed = true)
        assertEquals(listOf(false, true), listOf(lock.locked, start().locked)) // a new process
    }

    @Test
    fun theCheckItselfCanTakeLong() {
        saved = true
        val lock = start()
        lock.asked(possible = true)
        lock.away(LOCK_AFTER_MS) // before Android 11 it is another screen
        assertFalse(lock.due)
        lock.answered(false)
        assertEquals(listOf(true, false), listOf(lock.locked, lock.due))
        lock.ask()
        lock.asked(possible = false) // the phone's screen lock was removed
        assertTrue(lock.locked && lock.impossible)
        lock.away(1000)
        assertTrue(lock.locked && lock.due)
    }
}
