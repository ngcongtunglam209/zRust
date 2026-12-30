package app.zrust.unofficial.nativetest

import java.time.Instant
import java.time.ZonedDateTime
import java.time.format.DateTimeFormatter

/** The title of a person whose name is not known. Same as in src/mobile.rs. */
const val UNKNOWN_CONTACT = "Unknown contact"

/** A row of the inbox, with the fields the Rust core will send. */
data class Conversation(
    val id: Long,
    val isGroup: Boolean,
    val title: String,
    val preview: String,
    val lastTsMs: Long,
    val unread: Boolean,
    val loadsOlder: Boolean,
)

/** The time today, `yesterday`, or the date, with the year only for another year. Same as `times::inbox`. */
fun timeLabel(timeMs: Long, now: ZonedDateTime, yesterday: String): String {
    if (timeMs <= 0) return ""
    val time = Instant.ofEpochMilli(timeMs).atZone(now.zone)
    val pattern = when {
        time.toLocalDate() == now.toLocalDate() -> "HH:mm"
        time.toLocalDate() == now.toLocalDate().minusDays(1) -> return yesterday
        time.year == now.year -> "dd/MM"
        else -> "dd/MM/yyyy"
    }
    return time.format(DateTimeFormatter.ofPattern(pattern))
}
