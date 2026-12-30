package app.zrust.unofficial

import java.time.Instant
import java.time.ZonedDateTime
import java.time.format.DateTimeFormatter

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
