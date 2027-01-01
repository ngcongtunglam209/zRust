package app.zrust.unofficial

import android.graphics.Bitmap
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import java.nio.ByteBuffer
import org.json.JSONArray
import org.json.JSONObject

/** What the core reports, see `UiEvent` in `src/app_core.rs`. */
sealed interface Event {
    data class Busy(val on: Boolean) : Event
    data class Status(val text: String, val error: Boolean) : Event
    data class AskQuestion(
        val title: String,
        val message: String,
        val choices: List<Choice>,
        /** 0 when Zalo did not say how many. */
        val required: Int,
        /** Why the last answer was refused. */
        val rejection: String?,
    ) : Event
    data class ChoicesSelected(val selected: List<Boolean>) : Event
    /** Zalo sent a code. Not a data class, because a second code can look the same. */
    class AskCode(val way: String, val waitMinutes: Int) : Event
    class AskCaptcha(val picture: Pixels) : Event
    data class SignedIn(val account: String) : Event
    data object SignInCancelled : Event
    data class LoggingOut(val on: Boolean) : Event
    data object SignedOut : Event
    /** Follows `SignedOut` when Zalo ended the session, not the user. */
    data object SessionOver : Event
    data class Inbox(val conversations: List<Conversation>) : Event
    data class LoadFailed(val on: Boolean) : Event
    data object Connected : Event
    data class LiveDown(val on: Boolean) : Event
    data class Sending(val threadId: Long, val message: Message) : Event
    /** How many bytes Zalo has. At the total only its confirmation is missing. */
    data class UploadProgress(val sent: Long, val total: Long) : Event
    /**
     * `error` is null when Zalo confirmed the message. Otherwise the text belongs back in the draft; it
     * is empty if the message was not text.
     */
    data class SendDone(val threadId: Long, val text: String, val error: String?) : Event
    /** Bytes so far. `total` is 0 if unknown. */
    data class DownloadProgress(
        val threadId: Long,
        val id: Long,
        val tsMs: Long,
        val received: Long,
        val total: Long,
    ) : Event
    /**
     * `path` is in the cache folder `downloads`, and `name` is what to save it as. The sender chose what
     * is in the file. Both are null with an `error`.
     */
    data class DownloadDone(
        val threadId: Long,
        val id: Long,
        val tsMs: Long,
        val path: String?,
        val name: String?,
        val error: String?,
    ) : Event
    /** `error` is null when Zalo confirmed the recall or reaction. An `Inbox` with the change follows. */
    data class ChangeDone(val threadId: Long, val error: String?) : Event
    /** All messages of the conversation. With an `error` there are none, and nothing changed. */
    data class Older(
        val threadId: Long,
        val messages: List<Message>,
        val more: Boolean,
        val error: String?,
    ) : Event
    data class Members(
        val members: List<Member>,
        val received: Int,
        val total: Int,
        val hidden: Boolean,
    ) : Event
    data class MembersFailed(val error: String) : Event
    /** Either `profile` or `error` is null. */
    data class Profile(val id: Long, val profile: app.zrust.unofficial.Profile?, val error: String?) : Event
    /** By name. With an `error` it is the list from before, if there was one. */
    data class Friends(val friends: List<Friend>, val error: String?) : Event
    /** The voice call with `peer` changed. There is one at a time. `refusal` is what Zalo says if it refused it. */
    data class Call(val peer: Long, val outgoing: Boolean, val step: CallStep, val refusal: String = "") : Event
    /** With an `error` there is only the built-in pack. */
    data class StickerPacks(val packs: List<Int>, val error: String?) : Event
    data class StickerPack(
        val pack: Int,
        val name: String,
        val stickers: List<Sticker>,
        val error: String?,
    ) : Event
    /** `picture` is null when it could not be loaded. */
    class Picture(val url: String, val maxSize: Int, val picture: Pixels?) : Event
    /** The sign-in step failed, but its question or captcha stays for another try. */
    data class Failed(val message: String) : Event
}

data class Choice(val label: String, val avatarUrl: String)

data class Sticker(val id: Int, val pack: Int, val kind: Int, val picture: String)

/** `role` is "Owner", "Admin" or empty, and `avatar` can be empty. */
data class Member(val id: Long, val name: String, val role: String, val avatar: String = "")

/** `name` can be "Unknown contact", and `avatar` empty. */
data class Friend(val id: Long, val name: String, val avatar: String)

/** What a person shares; the rest is empty. */
data class Profile(
    val name: String,
    val username: String = "",
    val bio: String = "",
    /** "Male", "Female" or empty. */
    val gender: String = "",
    val birthday: String = "",
    /** Only the user's own. */
    val phone: String = "",
    val avatar: String = "",
    val cover: String = "",
    val official: Boolean = false,
    val business: Boolean = false,
)

data class Conversation(
    val id: Long,
    val isGroup: Boolean,
    val title: String,
    val preview: String,
    val lastTsMs: Long,
    val unread: Boolean,
    val loadsOlder: Boolean,
    /** Muted in Zalo at the moment. */
    val muted: Boolean,
    /** Oldest first. */
    val messages: List<Message>,
    /** Empty if there is none, and for a person who is not looked up. */
    val avatar: String = "",
)

data class Message(
    /** 0 until Zalo gives the message one. */
    val id: Long,
    val tsMs: Long,
    /** Only set for other people's messages in a group. */
    val sender: String,
    val text: String,
    /** The first web address in it. */
    val link: String,
    /** Address of the photo or sticker. */
    val picture: String,
    val fromMe: Boolean,
    /** Zalo has not confirmed it yet. */
    val sending: Boolean,
    /** What `Core.download` can get. */
    val file: FileInfo? = null,
    /** The user's own, and of a kind that Zalo can take back. */
    val canRecall: Boolean = false,
    val canReply: Boolean = false,
    /** What this message replies to. */
    val quote: Quote? = null,
    /** The most frequent first. */
    val reactions: List<Reaction> = emptyList(),
    /** Address of the sender's picture, if they are in the friends list the core holds. */
    val avatar: String = "",
    /** If it has parts, they hold all of `text`. */
    val card: Card = Card(),
)

/** What an official account laid out, or a shared link with its preview. The first part is the header. */
data class Card(val parts: List<CardItem> = emptyList(), val buttons: List<CardItem> = emptyList())

/** A tap opens `link`, or writes `reply` into the message box. Empty strings for what it does not have. */
data class CardItem(val title: String, val text: String = "", val picture: String = "", val link: String = "", val reply: String = "")

/** `count` people, and the user is one of them if `mine`. */
data class Reaction(val emoji: String, val count: Int, val mine: Boolean)

/** `sender` can be empty. `text` is short, and for anything but text only its kind. */
data class Quote(val sender: String, val text: String, val fromMe: Boolean)

/** The sender chose all of it. `size` is in bytes, 0 if unknown. */
data class FileInfo(val name: String, val size: Long, val video: Boolean)

/** A picture from bytes: red, green, blue, and an alpha that is not multiplied into them. */
class Pixels(val width: Int, val height: Int, rgba: ByteArray) {
    // Made here, on the core's thread, because a large photo takes a while.
    private val argb = IntArray(width * height).also { ByteBuffer.wrap(rgba).asIntBuffer().get(it) }
        .apply { forEachIndexed { i, pixel -> this[i] = pixel.rotateRight(8) } }

    fun toImage(): ImageBitmap =
        Bitmap.createBitmap(argb, width, height, Bitmap.Config.ARGB_8888).asImageBitmap()
}

fun readEvent(json: String, pixels: ByteArray): Event {
    val event = JSONObject(json)
    return when (val type = event.getString("type")) {
        "Busy" -> Event.Busy(event.getBoolean("on"))
        "Status" -> Event.Status(event.getString("text"), event.getBoolean("error"))
        "AskQuestion" -> Event.AskQuestion(
            title = event.getString("title"),
            message = event.getString("message"),
            choices = event.getJSONArray("choices").objects {
                Choice(it.getString("label"), it.getString("avatar_url"))
            },
            required = event.getInt("required"),
            rejection = event.text("rejection"),
        )
        "ChoicesSelected" -> {
            val selected = event.getJSONArray("selected")
            Event.ChoicesSelected(List(selected.length()) { selected.getBoolean(it) })
        }
        "AskCode" -> Event.AskCode(event.getString("way"), event.getInt("wait_minutes"))
        "AskCaptcha" -> Event.AskCaptcha(Pixels(event.getInt("width"), event.getInt("height"), pixels))
        "SignedIn" -> Event.SignedIn(event.getString("account"))
        "SignInCancelled" -> Event.SignInCancelled
        "LoggingOut" -> Event.LoggingOut(event.getBoolean("on"))
        "SignedOut" -> Event.SignedOut
        "SessionOver" -> Event.SessionOver
        "Inbox" -> Event.Inbox(event.getJSONArray("conversations").objects(::conversation))
        "LoadFailed" -> Event.LoadFailed(event.getBoolean("on"))
        "Connected" -> Event.Connected
        "LiveDown" -> Event.LiveDown(event.getBoolean("on"))
        "Sending" -> Event.Sending(event.getLong("thread_id"), message(event.getJSONObject("message")))
        "UploadProgress" -> Event.UploadProgress(event.getLong("sent"), event.getLong("total"))
        "SendDone" -> Event.SendDone(event.getLong("thread_id"), event.getString("text"), event.text("error"))
        "DownloadProgress" -> Event.DownloadProgress(
            threadId = event.getLong("thread_id"),
            id = event.getLong("id"),
            tsMs = event.getLong("ts_ms"),
            received = event.getLong("received"),
            total = event.getLong("total"),
        )
        "DownloadDone" -> Event.DownloadDone(
            threadId = event.getLong("thread_id"),
            id = event.getLong("id"),
            tsMs = event.getLong("ts_ms"),
            path = event.text("path"),
            name = event.text("name"),
            error = event.text("error"),
        )
        "ChangeDone" -> Event.ChangeDone(event.getLong("thread_id"), event.text("error"))
        "Older" -> Event.Older(
            threadId = event.getLong("thread_id"),
            messages = event.getJSONArray("messages").objects(::message),
            more = event.getBoolean("more"),
            error = event.text("error"),
        )
        "Members" -> Event.Members(
            members = event.getJSONArray("members").objects {
                Member(it.getLong("id"), it.getString("name"), it.getString("role"), it.getString("avatar"))
            },
            received = event.getInt("received"),
            total = event.getInt("total"),
            hidden = event.getBoolean("hidden"),
        )
        "MembersFailed" -> Event.MembersFailed(event.getString("error"))
        "Profile" -> {
            val profile = event.optJSONObject("profile")?.run {
                Profile(
                    name = getString("name"),
                    username = getString("username"),
                    bio = getString("bio"),
                    gender = getString("gender"),
                    birthday = getString("birthday"),
                    phone = getString("phone"),
                    avatar = getString("avatar"),
                    cover = getString("cover"),
                    official = getBoolean("official"),
                    business = getBoolean("business"),
                )
            }
            Event.Profile(event.getLong("id"), profile, event.text("error"))
        }
        "Friends" -> Event.Friends(
            friends = event.getJSONArray("friends").objects {
                Friend(it.getLong("id"), it.getString("name"), it.getString("avatar"))
            },
            error = event.text("error"),
        )
        "Call" -> Event.Call(event.getLong("peer"), event.getBoolean("outgoing"), CallStep.valueOf(event.getString("state")), event.getString("refusal"))
        "StickerPacks" -> {
            val packs = event.getJSONArray("packs")
            Event.StickerPacks(List(packs.length()) { packs.getInt(it) }, event.text("error"))
        }
        "StickerPack" -> Event.StickerPack(
            pack = event.getInt("pack"),
            name = event.getString("name"),
            stickers = event.getJSONArray("stickers").objects {
                Sticker(it.getInt("id"), it.getInt("pack"), it.getInt("kind"), it.getString("picture"))
            },
            error = event.text("error"),
        )
        "Picture" -> {
            val width = event.getInt("width")
            Event.Picture(
                url = event.getString("url"),
                maxSize = event.getInt("max_size"),
                picture = if (width == 0) null else Pixels(width, event.getInt("height"), pixels),
            )
        }
        "Failed" -> Event.Failed(event.getString("message"))
        else -> throw IllegalArgumentException("Unknown event $type")
    }
}

private fun conversation(json: JSONObject) = Conversation(
    id = json.getLong("id"),
    isGroup = json.getBoolean("is_group"),
    title = json.getString("title"),
    preview = json.getString("preview"),
    lastTsMs = json.getLong("last_ts_ms"),
    unread = json.getBoolean("unread"),
    loadsOlder = json.getBoolean("loads_older"),
    muted = json.getBoolean("muted"),
    messages = json.getJSONArray("messages").objects(::message),
    avatar = json.getString("avatar"),
)

private fun message(json: JSONObject) = Message(
    id = json.getLong("id"),
    tsMs = json.getLong("ts_ms"),
    sender = json.getString("sender"),
    text = json.getString("text"),
    link = json.getString("link"),
    picture = json.getString("picture"),
    fromMe = json.getBoolean("from_me"),
    sending = json.getBoolean("sending"),
    file = json.optJSONObject("file")?.run { FileInfo(getString("name"), getLong("size"), getBoolean("video")) },
    canRecall = json.getBoolean("can_recall"),
    canReply = json.getBoolean("can_reply"),
    quote = json.optJSONObject("quote")?.run { Quote(getString("sender"), getString("text"), getBoolean("from_me")) },
    reactions = json.getJSONArray("reactions").objects { Reaction(it.getString("emoji"), it.getInt("count"), it.getBoolean("mine")) },
    avatar = json.getString("avatar"),
    card = json.getJSONObject("card").run { Card(getJSONArray("parts").objects(::cardItem), getJSONArray("buttons").objects(::cardItem)) },
)

private fun cardItem(json: JSONObject) = CardItem(
    title = json.getString("title"),
    text = json.getString("text"),
    picture = json.getString("picture"),
    link = json.getString("link"),
    reply = json.getString("reply"),
)

private fun JSONObject.text(name: String) = if (isNull(name)) null else getString(name)

private fun <T> JSONArray.objects(read: (JSONObject) -> T) = List(length()) { read(getJSONObject(it)) }
