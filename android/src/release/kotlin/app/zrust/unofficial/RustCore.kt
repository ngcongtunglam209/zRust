package app.zrust.unofficial

import android.content.Context

fun createCore(): Core = RustCore

/** Incoming calls worked on a real account (2027-01-01). Off until the user wants them in a release. */
const val HAS_CALLS = false

@Suppress("UNUSED_PARAMETER") // the debug build needs it
fun openUpdate(context: Context, address: String) = openGitHub(address)

/** The functions of `src/bridge.rs`. */
object RustCore : Core {
    init {
        System.loadLibrary("zrust")
    }

    override fun start(dataDir: String, onEvent: (Event) -> Unit) =
        startCore(dataDir) { json, pixels -> onEvent(readEvent(json, pixels)) }

    private external fun startCore(dataDir: String, listener: CoreListener): String?
    external override fun restoreSession(): String?
    external override fun setVisible(visible: Boolean)
    external override fun setStayConnected(on: Boolean)
    external override fun setInCall(on: Boolean)
    external override fun signIn(phone: String, password: String)
    external override fun toggleChoice(index: Int)
    external override fun answerQuestion(phone: String, password: String)
    external override fun answerCaptcha(phone: String, password: String, answer: String)
    external override fun cancelSignIn()
    external override fun logOut(deleteMessages: Boolean)
    external override fun loadMessages()
    external override fun backupNeedsCode(): Boolean
    external override fun restoreBackup(code: String)
    external override fun markOpened(threadId: Long)
    external override fun loadProfile(id: Long)
    external override fun loadFriends()
    external override fun startChat(id: Long): Boolean
    external override fun startCall(peer: Long, isGroup: Boolean): Boolean
    external override fun acceptCall()
    external override fun hangUp()
    external override fun loadSenderPictures(groupId: Long)
    external override fun setHidesStrangers(on: Boolean)
    external override fun registerPush(token: String)
    external override fun takePush(content: String)
    external override fun setTakesCalls(on: Boolean)
    external override fun speak(frame: ShortArray): Boolean
    external override fun listen(frame: ShortArray): Boolean
    external override fun loadMembers(groupId: Long): Boolean
    external override fun loadOlder(threadId: Long, isGroup: Boolean): Boolean
    external override fun download(threadId: Long, id: Long, tsMs: Long): Boolean
    external override fun cancelDownload()
    external override fun sendText(threadId: Long, isGroup: Boolean, text: String, replyTo: Long): Boolean
    external override fun sendPhoto(threadId: Long, isGroup: Boolean, path: String): Boolean
    external override fun sendFile(threadId: Long, isGroup: Boolean, path: String, name: String): Boolean
    external override fun sendVideo(
        threadId: Long, isGroup: Boolean, path: String, poster: String, width: Int, height: Int, durationMs: Long,
    ): Boolean
    external override fun sendSticker(threadId: Long, isGroup: Boolean, id: Int, pack: Int, kind: Int): Boolean
    external override fun recall(threadId: Long, id: Long): Boolean
    external override fun react(threadId: Long, id: Long, emoji: String, on: Boolean): Boolean
    external override fun loadStickerPack(pack: Int): Boolean
    external override fun loadStickerPacks()
    external override fun loadPicture(url: String, maxSize: Int)
}

/** `json` carries names and messages: never log it. */
fun interface CoreListener {
    fun onEvent(json: String, pixels: ByteArray)
}
