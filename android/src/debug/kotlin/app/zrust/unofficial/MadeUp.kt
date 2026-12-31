package app.zrust.unofficial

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

private val FILES = listOf(
    FileInfo("Ghi chú thử.txt", 35, video = false),
    FileInfo("Example app.apk", 9_000_000, video = false),
    FileInfo("video.mp4", 48_000_000, video = true),
    FileInfo("Tệp ví dụ có cái tên rất dài để xem phần cuối của nó có còn đọc được hay không.txt", 0, video = false),
    FileInfo("This one fails.pdf", 2_000_000, video = false),
    FileInfo("This one is refused.zip", 2_000_000, video = false),
)

const val MUTED_GROUP = 6

/** Has the `FILES`, just before its newest message. */
private const val FILES_CHAT = 2

/** Has the `CARDS`, just before its newest message. */
private const val CARDS_CHAT = 5

private val CARDS = listOf(
    Card(buttons = listOf(CardItem("Xem trang", link = "https://example.com/made-up/shop"), CardItem("Xem bảng giá", reply = "#banggia"), CardItem("Gọi tổng đài"))),
    Card(listOf(CardItem("Một trang ví dụ", "Phần mô tả của liên kết", "made-up:broken/card", "https://example.com/made-up/page"))),
    Card(
        listOf(
            CardItem("Ưu đãi ví dụ trong tuần", "Phần mô tả dài hơn một dòng để xem nó xuống dòng ra sao.", "made-up:photo/card", "https://example.com/made-up/1"),
            CardItem("Dòng có ảnh và liên kết", picture = "made-up:photo/row", link = "https://example.com/made-up/2"),
            CardItem("Dòng không có gì để mở"),
        ),
        listOf(CardItem("Mua ngay", link = "https://example.com/made-up/3")),
    ),
)

/** 200 rows, enough to judge scrolling, from now back to more than a year ago. */
fun madeUpConversations(now: ZonedDateTime): List<Conversation> = List(200) { i ->
    val isGroup = i % 3 == 2
    val isMyCloud = i == 3
    val number = i + 1
    val last = now.minusMinutes(15L * i * i).toInstant().toEpochMilli()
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
        lastTsMs = last,
        unread = i < 12 && i % 4 != 3,
        loadsOlder = isGroup || isMyCloud,
        muted = number == MUTED_GROUP,
        messages = madeUpMessages(40, i, last, isGroup).mapIndexed { row, message ->
            val file = if (number == FILES_CHAT) FILES.getOrNull(38 - row) else null
            val card = if (number == CARDS_CHAT) CARDS.getOrNull(38 - row) else null
            if (card != null) {
                val text = card.parts.joinToString("\n") { it.title }.ifEmpty { "Chào bạn, bạn cần gì?" }
                message.copy(text = text, link = card.parts.firstOrNull()?.link.orEmpty(), picture = "", fromMe = false, canRecall = false, card = card)
            } else if (file == null) message else message.copy(text = if (file.video) "[Video]" else "[File]", link = "", picture = "", file = file)
        },
        avatar = if (number % 2 == 0 && !isMyCloud) "made-up:avatar/$number" else "",
    )
}

/** `count` messages up to `last`, a few hours apart; the newest is text number `end`. */
private fun madeUpMessages(count: Int, end: Int, last: Long, isGroup: Boolean) = List(count) { row ->
    val back = count - 1 - row
    val i = end + 7 * count - back
    val fromMe = back % 3 == 1
    val link = if (back % 11 == 3) "https://example.com/made-up/page?number=$back" else ""
    Message(
        id = last - back,
        tsMs = last - back * 5 * 3_600_000L,
        sender = if (isGroup && !fromMe) PEOPLE[i % PEOPLE.size] else "",
        text = when {
            link != "" -> "Xem thử $link"
            back % 13 == 5 -> "[Sticker]"
            else -> TEXTS[i % TEXTS.size]
        },
        link = link,
        picture = when {
            link != "" -> ""
            back % 13 == 5 -> "made-up:sticker"
            TEXTS[i % TEXTS.size] != "[Photo]" -> ""
            back % 2 == 0 -> "made-up:photo/$i"
            else -> "made-up:broken/$i"
        },
        fromMe = fromMe,
        sending = false,
        canRecall = fromMe,
        canReply = true,
        quote = if (back % 7 == 2) Quote(if (isGroup) PEOPLE[back % PEOPLE.size] else "", TEXTS[back % TEXTS.size], back % 2 == 0) else null,
        reactions = if (back % 5 == 1) listOf(Reaction("❤️", 3, mine = back % 2 == 0), Reaction("😆", 1, mine = false)) else emptyList(),
        avatar = if (isGroup && !fromMe && i % 2 == 0) "made-up:avatar/${i % PEOPLE.size}" else "",
    )
}

fun madeUpOlder(conversation: Conversation): List<Message> {
    val oldest = conversation.messages.first()
    return madeUpMessages(30, 1, oldest.tsMs - 3_600_000, conversation.isGroup)
}

val MADE_UP_CHOICES = PEOPLE.mapIndexed { i, name -> Choice(name, if (i == 3) "" else "made-up:friend/$i") }

/** The first ones have a conversation already. One has no name and some have no picture. */
val MADE_UP_FRIENDS = List(40) { i ->
    val id = if (i < 5) listOf(1L, 2, 5, 8, 10)[i] else 1000L + i
    val name = if (i == 20) UNKNOWN_CONTACT else "${PEOPLE[((id - 1) % PEOPLE.size).toInt()]} $id"
    Friend(id, name, if (i % 6 == 3) "" else if (i % 6 == 4) "made-up:broken/$id" else "made-up:avatar/$id")
}.sortedBy { it.name.lowercase() }

val MADE_UP_MEMBERS = List(40) { i ->
    Member(i + 1L, "${PEOPLE[i % PEOPLE.size]} ${i + 1}", if (i == 0) "Owner" else if (i < 3) "Admin" else "", if (i % 2 == 0) "made-up:avatar/$i" else "")
}

fun madeUpProfile(id: Long): Profile {
    val bare = Profile(if (id == OWN_PROFILE) FAKE_ACCOUNT else "${PEOPLE[((id - 1) % PEOPLE.size).toInt()]} $id")
    if (id == 2L) return bare
    return bare.copy(
        username = "madeup$id",
        bio = "Đây là phần giới thiệu thử.\nA second line.",
        gender = if (id % 2 == 0L) "Male" else "Female",
        birthday = if (id == OWN_PROFILE) "01/02/2000" else "01/02",
        phone = if (id == OWN_PROFILE) "0000 000 000" else "",
        avatar = "made-up:avatar/$id",
        cover = "made-up:cover/$id",
        official = id == 7L,
    )
}

/** A colour gradient whose left edge fades out. */
fun madeUpPicture(width: Int, height: Int): Pixels {
    val rgba = ByteArray(width * height * 4)
    for (y in 0 until height) for (x in 0 until width) {
        val at = (y * width + x) * 4
        rgba[at] = (x * 255 / width).toByte()
        rgba[at + 1] = (y * 255 / height).toByte()
        rgba[at + 2] = 160.toByte()
        rgba[at + 3] = minOf(255, x * 1020 / width).toByte()
    }
    return Pixels(width, height, rgba)
}
