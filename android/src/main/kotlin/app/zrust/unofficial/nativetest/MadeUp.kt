package app.zrust.unofficial.nativetest

import java.time.ZonedDateTime

// Every name says that it is a test: none may belong to a real person.
private val PEOPLE = listOf(
    "Nguyễn Thử Nghiệm", "Trần Ví Dụ", "Sample Person", "Lê Giả Định", "Đỗ Minh Họa", "Test Contact", "Phạm Không Có Thật",
)
private val GROUPS = listOf(
    "Nhóm thử nghiệm", "Example group", "Nhóm ví dụ có cái tên rất dài để xem chữ bị cắt ở đâu", "Test team",
)
private val TEXTS = listOf(
    "Đây là tin nhắn thử.",
    "This is a sample message.",
    "Câu này được viết dài hơn một dòng để xem phần cuối có bị cắt gọn gàng hay không.",
    "👋 😀 👍🏽",
    "Ok",
    "[Photo]",
    "A longer sample message, written only to see where the end of the line is cut off.",
)

/** 200 rows, enough to judge scrolling, from now back to more than a year ago. */
fun madeUpConversations(now: ZonedDateTime): List<Conversation> = List(200) { i ->
    val isGroup = i % 3 == 2
    val isMyCloud = i == 3
    val number = i + 1
    Conversation(
        id = number.toLong(),
        isGroup = isGroup,
        title = when {
            isMyCloud -> "My Cloud"
            isGroup -> "${GROUPS[i / 3 % GROUPS.size]} $number"
            i % 25 == 6 -> UNKNOWN_CONTACT
            else -> "${PEOPLE[i % PEOPLE.size]} $number"
        },
        preview = TEXTS[i % TEXTS.size],
        lastTsMs = now.minusMinutes(15L * i * i).toInstant().toEpochMilli(),
        unread = i < 12 && i % 4 != 3,
        loadsOlder = isGroup || isMyCloud,
    )
}
