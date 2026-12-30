package app.zrust.unofficial

import java.time.Instant
import java.time.ZoneId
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

/** Like `09:05`, or empty when the time is unknown. Same as `times::clock`. */
fun clock(timeMs: Long): String =
    if (timeMs <= 0) "" else Instant.ofEpochMilli(timeMs).atZone(ZoneId.systemDefault()).format(DateTimeFormatter.ofPattern("HH:mm"))

/** `today`, `yesterday` or the date, or empty when the time is unknown. Same as `times::day`. */
fun dayLabel(timeMs: Long, now: ZonedDateTime, today: String, yesterday: String): String {
    if (timeMs <= 0) return ""
    val day = Instant.ofEpochMilli(timeMs).atZone(now.zone).toLocalDate()
    return when (day) {
        now.toLocalDate() -> today
        now.toLocalDate().minusDays(1) -> yesterday
        else -> day.format(DateTimeFormatter.ofPattern("dd/MM/yyyy"))
    }
}
