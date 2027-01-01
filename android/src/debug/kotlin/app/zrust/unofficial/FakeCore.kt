package app.zrust.unofficial

import android.content.Context
import android.os.Handler
import android.os.HandlerThread
import java.io.File
import java.io.FilterInputStream
import java.io.InputStream
import java.security.MessageDigest
import java.time.ZonedDateTime
import java.util.UUID
import org.json.JSONArray
import org.json.JSONObject

fun createCore(): Core = FakeCore()

private var updateFailed = false

/**
 * Plays GitHub: version 9.9.9 is this same APK, so Android really installs it. The first download is
 * cut off.
 */
/** Made-up data needs no pushes. */
@Suppress("UNUSED_PARAMETER")
fun askForPushes(context: Context, onEnd: (String?) -> Unit) {}

fun stopPushes(context: Context, tellZalo: () -> Unit) {}

fun openUpdate(context: Context, address: String): InputStream {
    val apk = File(context.applicationInfo.sourceDir)
    Thread.sleep(700)
    if (address == LATEST_RELEASE) {
        val sha256 = MessageDigest.getInstance("SHA-256").digest(apk.readBytes()).joinToString("") { "%02x".format(it) }
        val asset = JSONObject().put("name", "zrust.apk").put("browser_download_url", "made-up:apk")
            .put("size", apk.length()).put("digest", "sha256:$sha256")
        return JSONObject().put("tag_name", "v9.9.9").put("assets", JSONArray().put(asset))
            .put("body", "- Bản thử: không có gì mới.\n- The first download fails, the second one works.")
            .toString().byteInputStream()
    }
    val fails = !updateFailed
    updateFailed = true
    return object : FilterInputStream(apk.inputStream()) {
        private var left = if (fails) apk.length() / 2 else Long.MAX_VALUE

        override fun read(buffer: ByteArray, offset: Int, length: Int): Int {
            Thread.sleep(15)
            left -= length
            return if (left < 0) -1 else super.read(buffer, offset, length)
        }
    }
}

const val FAKE_ACCOUNT = "a made-up account"

/**
 * Plays the core with made-up data, to try the screens without Zalo. It starts signed in. Log out to
 * reach the sign-in, where any phone number and password lead to a question, then a captcha.
 * A message or file name with "fail" in it is not sent, and "offline" ends the live updates until
 * Refresh. The first sticker pack that is not built in fails once. With notifications on, a message
 * comes a few seconds after the app leaves the screen, each time in another conversation. Every fourth
 * one is for a muted group and must stay silent. One message is sent at a time, as by the real core.
 * Recalling a message with "refuse" in it is refused, and one with "silent" is not confirmed. A reaction to one with "refuse" fails too.
 * Chat 2 also has files and a video to download: by its name, one fails and one is refused, and the
 * big ones take a while.
 * The friends list fails the first time, works the second time, is empty the third time, and so on.
 * The profile of chat 2 shares nothing, and that of chat 5 fails every other time.
 * The first call is answered, the second one declined, and so on. Turning on "Take calls" brings one from chat 1, and
 * while it is on, with notifications on too, another one comes 10 seconds after the app leaves the screen. The caller
 * gives up after 30 seconds.
 */
class FakeCore : Core {
    private val thread by lazy { Handler(HandlerThread("fake core").apply { start() }.looper) }
    private lateinit var emit: (Event) -> Unit
    private var conversations = madeUpConversations(ZonedDateTime.now())
    private var selected = List(MADE_UP_CHOICES.size) { false }
    private var pages = 0
    private var packFailed = false
    private var visible = false
    private var stayConnected = false
    private var takesCalls = false
    private var hidesStrangers = false
    private var arrived = 0
    private var sending = false
    private var profileFailed = false
    private var friends = emptyList<Friend>()
    private var friendsLoads = 0
    private lateinit var downloads: File
    private var download = 0 // number of the running one, or 0
    private var downloadsStarted = 0
    private var call: Event.Call? = null
    private var callsPlayed = 0
    private var callsStarted = 0

    private fun later(run: () -> Unit) {
        thread.postDelayed(run, 700)
    }

    private fun status(text: String, error: Boolean = false) = emit(Event.Status(text, error))

    /** Busy with a status text, then the result. */
    private fun work(text: String, done: () -> Unit) {
        emit(Event.Busy(true))
        status(text)
        later {
            emit(Event.Busy(false))
            done()
        }
    }

    override fun start(dataDir: String, onEvent: (Event) -> Unit): String? {
        emit = onEvent
        downloads = File(dataDir).resolveSibling("cache/downloads").apply { deleteRecursively() }
        return null
    }

    override fun restoreSession(): String {
        loadMessages()
        return FAKE_ACCOUNT
    }

    override fun setVisible(visible: Boolean) {
        this.visible = visible
        if (visible || !stayConnected) return
        thread.postDelayed({ if (!this.visible && stayConnected && takesCalls) callIn() }, 10_000)
        thread.postDelayed({
            if (!stayConnected) return@postDelayed
            val id = listOf(1, 2, 3, MUTED_GROUP)[arrived++ % 4].toLong()
            val to = conversations.first { it.id == id }
            val now = System.currentTimeMillis()
            val sender = if (to.isGroup) "Test Contact" else ""
            val message = Message(now, now, sender, "Tin nhắn thử $arrived", "", "", fromMe = false, sending = false, canReply = true)
            change(to.id) {
                it.copy(messages = it.messages + message, preview = message.text, lastTsMs = now, unread = true)
            }
            conversations = conversations.sortedByDescending { it.lastTsMs }
            emit(Event.Inbox(conversations))
            // The sender takes back every second one.
            if (arrived % 2 == 0) thread.postDelayed({ takeBack(to.id, message.id) }, 4000)
        }, 4000)
    }

    override fun setStayConnected(on: Boolean) {
        stayConnected = on
    }

    override fun signIn(phone: String, password: String) {
        if (phone.isBlank() || password.isEmpty()) return status("Enter your phone number and password.", true)
        work("Signing in with your phone and password...") { ask(null) }
    }

    private fun ask(rejection: String?) {
        selected = selected.map { false }
        emit(Event.AskQuestion("Made-up question", "Choose two friends.", MADE_UP_CHOICES, 2, rejection))
    }

    override fun toggleChoice(index: Int) {
        selected = selected.mapIndexed { i, on -> if (i == index) !on else on }
        emit(Event.ChoicesSelected(selected))
    }

    /** The first two choices are the right ones. */
    override fun answerQuestion(phone: String, password: String) {
        val right = selected.withIndex().all { (i, on) -> on == (i < 2) }
        work("Checking the security answer...") {
            if (right) emit(Event.AskCode("Email\na***@example.com", 1)) else ask("That answer is wrong.")
        }
    }

    override fun answerCode(phone: String, password: String, code: String) =
        work("Checking the code...") {
            emit(if (code == "000000") Event.Failed("Wrong code.") else Event.AskCaptcha(madeUpPicture(200, 80)))
        }

    override fun answerCaptcha(phone: String, password: String, answer: String) =
        work("Checking the captcha...") {
            if (answer.contains("fail")) {
                emit(Event.Failed("Zalo did not accept the captcha."))
            } else {
                emit(Event.SignedIn(FAKE_ACCOUNT))
                loadMessages()
            }
        }

    override fun cancelSignIn() {
        emit(Event.SignInCancelled)
        status("Sign-in cancelled. Enter your phone number and password.")
    }

    override fun logOut(deleteMessages: Boolean) {
        emit(Event.LoggingOut(true))
        later {
            download = 0
            downloads.deleteRecursively()
            emit(Event.LoggingOut(false))
            emit(Event.SignedOut)
            status("Logged out.")
        }
    }

    override fun loadMessages() = work("Loading messages...") {
        emit(Event.Connected)
        emit(Event.LoadFailed(false))
        emit(Event.Inbox(conversations))
        status("")
    }

    override fun backupNeedsCode() = true

    override fun restoreBackup(code: String) = work("Restoring the backup...") {
        if (code.isBlank()) status("Enter the data access code.", true) else status("Restored 12 made-up messages.")
    }

    override fun markOpened(threadId: Long) = change(threadId) { it.copy(unread = false) }

    private fun change(threadId: Long, change: (Conversation) -> Conversation) {
        conversations = conversations.map { if (it.id == threadId) change(it) else it }
    }

    override fun loadProfile(id: Long) = later {
        profileFailed = id == 5L && !profileFailed
        val profile = madeUpProfile(id).takeUnless { profileFailed }
        emit(Event.Profile(id, profile, if (profileFailed) "Zalo did not send this profile. Try again later." else null))
    }

    override fun loadFriends() = later {
        val fails = friendsLoads % 3 == 0
        if (!fails) friends = if (friendsLoads % 3 == 1) MADE_UP_FRIENDS else emptyList()
        friendsLoads += 1
        emit(Event.Friends(friends, if (fails) "Zalo did not answer. Try again in a moment." else null))
    }

    override fun startChat(id: Long) = friends.any { it.id == id }

    override fun startCall(peer: Long, isGroup: Boolean): Boolean {
        if (isGroup || call != null) return false
        play(Event.Call(peer, outgoing = true, CallStep.CONNECTING), CallStep.RINGING, if (callsStarted++ % 2 == 0) CallStep.ACTIVE else CallStep.DECLINED)
        return true
    }

    override fun acceptCall() = show(CallStep.ACTIVE)

    override fun hangUp() = show(CallStep.HUNG_UP)

    override fun loadSenderPictures(groupId: Long) {}

    /** Also forgets what was sent. The people in the groups all count as strangers. */
    override fun setHidesStrangers(on: Boolean) {
        if (on == hidesStrangers) return
        hidesStrangers = on
        conversations = madeUpConversations(ZonedDateTime.now()).map { chat ->
            if (!on) return@map chat
            chat.copy(avatar = if (chat.isGroup) chat.avatar else "", messages = chat.messages.map { it.copy(avatar = "") })
        }
        if (visible) loadMessages()
    }

    override fun registerPush(token: String) {}
    override fun unregisterPush() {}
    override fun takePush(content: String) {}

    override fun setTakesCalls(on: Boolean) {
        takesCalls = on
        if (on && visible) callIn() // not when the app starts with the switch on
    }

    private fun callIn() {
        if (call != null) return
        play(Event.Call(1, outgoing = false, CallStep.CONNECTING), CallStep.RINGING)
        val number = callsPlayed
        thread.postDelayed({ if (number == callsPlayed && call?.step == CallStep.RINGING) show(CallStep.THEY_HUNG_UP) }, 32_000)
    }

    /** One step after another, unless another call began meanwhile. */
    private fun play(started: Event.Call, vararg steps: CallStep) {
        val number = ++callsPlayed
        call = started
        emit(started)
        steps.forEachIndexed { i, step ->
            thread.postDelayed({ if (number == callsPlayed) show(step) }, 2000L * (i + 1))
        }
    }

    private fun show(step: CallStep) {
        val next = call?.copy(step = step) ?: return
        call = next.takeUnless { step.isOver }
        emit(next)
    }

    override fun setInCall(on: Boolean) {}

    // No sound: the microphone is asked for, but never used.
    override fun speak(frame: ShortArray) = false

    override fun listen(frame: ShortArray) = false

    override fun loadMembers(groupId: Long): Boolean {
        emit(Event.Busy(true))
        later {
            val members = if (hidesStrangers) MADE_UP_MEMBERS.map { it.copy(avatar = "") } else MADE_UP_MEMBERS
            emit(Event.Members(members, members.size, 45, hidden = false))
            emit(Event.Busy(false))
        }
        return true
    }

    /** Three pages, after one failure. */
    override fun loadOlder(threadId: Long, isGroup: Boolean): Boolean {
        later {
            pages += 1
            if (pages % 5 == 1) {
                emit(Event.Older(threadId, emptyList(), more = false, error = "No connection"))
            } else {
                change(threadId) { it.copy(messages = madeUpOlder(it) + it.messages) }
                val messages = conversations.first { it.id == threadId }.messages
                emit(Event.Older(threadId, messages, more = pages % 5 != 4, error = null))
            }
        }
        return true
    }

    /** 4 MB at a time. A small file has no progress, as in the real core. */
    override fun download(threadId: Long, id: Long, tsMs: Long): Boolean {
        val file = conversations.first { it.id == threadId }.messages.first { it.id == id }.file
        if (download != 0 || file == null || "refused" in file.name) return false
        val number = ++downloadsStarted
        download = number
        val total = if (file.size > 0) file.size else 12_000_000 // the row does not know this one
        fun receive(received: Long) {
            later {
                if (download != number) return@later
                if (received < total) {
                    emit(Event.DownloadProgress(threadId, id, tsMs, received, file.size))
                    receive(received + 4_000_000)
                    return@later
                }
                download = 0
                if ("fail" in file.name) {
                    val error = "Zalo no longer has this. It keeps files and videos only for a while."
                    emit(Event.DownloadDone(threadId, id, tsMs, null, null, error))
                    return@later
                }
                downloads.mkdirs()
                val saved = File(downloads, UUID.randomUUID().toString()).apply { writeText("Made up by the test build of zrust.\n") }
                emit(Event.DownloadDone(threadId, id, tsMs, saved.path, file.name, null))
            }
        }
        receive(4_000_000)
        return true
    }

    override fun cancelDownload() {
        download = 0
    }

    override fun sendText(threadId: Long, isGroup: Boolean, text: String, replyTo: Long): Boolean {
        val sent = text.trim()
        val original = conversations.find { it.id == threadId }?.messages?.find { it.id == replyTo }
        if (sent.isEmpty() || replyTo != 0L && original?.canReply != true) return false
        val quote = original?.run { Quote(sender, this.text.take(100), fromMe) }
        return send(threadId, sent, draft = sent, fails = "fail" in sent, quote = quote)
    }

    override fun sendPhoto(threadId: Long, isGroup: Boolean, path: String) =
        send(threadId, "[Photo]", picture = "made-up:photo/sent", megabytes = 4)

    override fun sendFile(threadId: Long, isGroup: Boolean, path: String, name: String) =
        send(threadId, "[File] Can't be opened here yet", megabytes = 10, fails = "fail" in name)

    override fun sendVideo(
        threadId: Long, isGroup: Boolean, path: String, poster: String, width: Int, height: Int, durationMs: Long,
    ) = send(threadId, "[Video] Can't be played here yet", megabytes = 20)

    override fun sendSticker(threadId: Long, isGroup: Boolean, id: Int, pack: Int, kind: Int) =
        send(threadId, "[Sticker]", picture = "made-up:sticker/$pack/$id")

    override fun recall(threadId: Long, id: Long): Boolean {
        val message = conversations.first { it.id == threadId }.messages.find { it.id == id }
        if (sending || message?.canRecall != true) return false
        sending = true
        later {
            sending = false
            val error = when {
                "refuse" in message.text -> "Zalo refused to recall this message (error 1), so the others can still see it. It may be too old."
                "silent" in message.text -> "Zalo did not confirm the recall, so the others may still see this message."
                else -> null
            }
            emit(Event.ChangeDone(threadId, error))
            if (error == null) takeBack(threadId, id)
        }
        return true
    }

    override fun react(threadId: Long, id: Long, emoji: String, on: Boolean): Boolean {
        val message = conversations.first { it.id == threadId }.messages.find { it.id == id }
        if (sending || message?.canReply != true) return false
        sending = true
        later {
            sending = false
            val refused = "refuse" in message.text
            emit(Event.ChangeDone(threadId, if (refused) "Zalo refused or did not confirm this reaction." else null))
            if (refused) return@later
            val others = message.reactions.filter { it.emoji != emoji }
            val count = (message.reactions.find { it.emoji == emoji }?.count ?: 0) + if (on) 1 else -1
            val reactions = if (count > 0) others + Reaction(emoji, count, on) else others
            change(threadId) { chat -> chat.copy(messages = chat.messages.map { if (it.id == id) it.copy(reactions = reactions) else it }) }
            emit(Event.Inbox(conversations))
        }
        return true
    }

    private fun takeBack(threadId: Long, id: Long) {
        change(threadId) { chat ->
            val text = chat.messages.first { it.id == id }.text.take(100)
            val messages = chat.messages.map {
                when {
                    it.id == id -> Message(id, it.tsMs, it.sender, "Message recalled", "", "", it.fromMe, sending = false)
                    it.quote?.text == text -> it.copy(quote = it.quote.copy(text = "Message recalled"))
                    else -> it
                }
            }
            chat.copy(messages = messages, preview = messages.last().text)
        }
        emit(Event.Inbox(conversations))
    }

    /** Uploads 2 MB at a time, then the message. */
    private fun send(
        threadId: Long, text: String, draft: String = "", picture: String = "", megabytes: Long = 0, fails: Boolean = false,
        quote: Quote? = null,
    ): Boolean {
        if (sending) return false
        sending = true
        val message = Message(0, System.currentTimeMillis(), "", text, "", "", fromMe = true, sending = true, quote = quote)
        emit(Event.Sending(threadId, message.copy(picture = if (megabytes == 0L) picture else "")))
        fun upload(done: Long) {
            if (done < megabytes) {
                later {
                    emit(Event.UploadProgress(done + 2, megabytes))
                    upload(done + 2)
                }
                return
            }
            later {
                sending = false
                emit(Event.SendDone(threadId, draft, if (fails) "Zalo did not confirm the message." else null))
                if (fails) return@later
                if (conversations.none { it.id == threadId }) {
                    val name = MADE_UP_FRIENDS.first { it.id == threadId }.name
                    conversations += Conversation(threadId, false, name, "", 0, false, false, false, emptyList())
                }
                change(threadId) {
                    val sent = message.copy(id = System.nanoTime(), picture = picture, sending = false, canRecall = true, canReply = true)
                    it.copy(messages = it.messages + sent, preview = text, lastTsMs = message.tsMs, unread = false)
                }
                conversations = conversations.sortedByDescending { it.lastTsMs }
                emit(Event.Inbox(conversations))
                if ("offline" in text) emit(Event.LiveDown(true))
            }
        }
        upload(0)
        return true
    }

    override fun loadStickerPacks() = later { emit(Event.StickerPacks(listOf(7, 8, 0), null)) }

    override fun loadStickerPack(pack: Int): Boolean {
        val fails = pack == 7 && !packFailed
        if (fails) packFailed = true
        later {
            val stickers = List(if (fails) 0 else 30) { Sticker(it + 1, pack, 2, "made-up:sticker/$pack/${it + 1}") }
            val error = if (fails) "Zalo did not answer. Try again in a moment." else null
            emit(Event.StickerPack(pack, if (fails) "" else "Bộ thử $pack", stickers, error))
        }
        return true
    }

    /** An address with "broken" in it never loads. */
    override fun loadPicture(url: String, maxSize: Int) = later {
        val picture = if ("broken" in url) null else madeUpPicture(maxSize, maxSize * 3 / 4)
        emit(Event.Picture(url, maxSize, picture))
    }
}
