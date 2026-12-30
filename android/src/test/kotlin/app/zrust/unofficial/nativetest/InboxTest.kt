package app.zrust.unofficial.nativetest

import java.time.ZonedDateTime
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class InboxTest {
    /** The same cases as `title_search` in src/mobile.rs. */
    @Test
    fun search() {
        assertTrue(titleMatches("Gia Đình", " "))
        assertTrue(titleMatches("Gia Đình", "đình gi"))
        assertFalse(titleMatches("Gia Đình", "gia minh"))
        assertTrue(titleMatches("Nguyễn Thị ĐÀO", "dao nguyen"))
        assertTrue(titleMatches("Nguyen", "nguyễn"))
        assertTrue(titleMatches("Nguye\u0302\u0303n", "nguyễn"))
        assertTrue(titleMatches("ƠƯỲ", "ouy"))
    }

    @Test
    fun times() {
        val now = ZonedDateTime.parse("2030-03-01T00:30:00+07:00")
        fun label(time: String) = timeLabel(ZonedDateTime.parse(time).toInstant().toEpochMilli(), now, "Yesterday")
        assertEquals("00:05", label("2030-03-01T00:05:00+07:00"))
        assertEquals("Yesterday", label("2030-02-28T23:59:00+07:00"))
        assertEquals("27/02", label("2030-02-27T23:59:00+07:00"))
        assertEquals("31/12/2029", label("2029-12-31T12:00:00+07:00"))
        assertEquals("", timeLabel(0, now, "Yesterday"))
    }
}
