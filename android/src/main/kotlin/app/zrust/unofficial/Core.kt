package app.zrust.unofficial

const val OWN_PROFILE = 0L

/**
 * The commands of the Rust core, see `src/app_core.rs`. They return at once; what happens then comes
 * back as events. The release build uses `RustCore`, the debug build the made-up `FakeCore`.
 */
interface Core {
    /**
     * Call once in the life of the process. Returns why it failed, or null. `onEvent` is called in
     * order, on another thread.
     */
    fun start(dataDir: String, onEvent: (Event) -> Unit): String?

    /** The account's name if there is a saved sign-in, which also starts loading its messages. */
    fun restoreSession(): String?

    /** The chat connection is open only while the app is visible, or stays connected. */
    fun setVisible(visible: Boolean)
    fun setStayConnected(on: Boolean)
    fun setInCall(on: Boolean)

    fun signIn(phone: String, password: String)
    fun toggleChoice(index: Int)
    fun answerQuestion(phone: String, password: String)
    fun answerCode(phone: String, password: String, code: String)
    fun answerCaptcha(phone: String, password: String, answer: String)
    fun cancelSignIn()
    fun logOut(deleteMessages: Boolean)

    fun loadMessages()

    /** Reads a file, so not on the main thread. */
    fun backupNeedsCode(): Boolean
    fun restoreBackup(code: String)
    fun markOpened(threadId: Long)

    /** Answered by an `Event.Profile` with the same ID. `OWN_PROFILE` is the user's own. */
    fun loadProfile(id: Long)

    /** Answered by an `Event.Friends`. Only when the user opens the list or tries again. */
    fun loadFriends()

    /**
     * Call before opening a conversation with someone from the last `Event.Friends` who has none yet, so
     * that it gets a title. It sends nothing. `false` for anyone else.
     */
    fun startChat(id: Long): Boolean

    /**
     * Rings the phone of a real person. `false` means that there is no connection or already a call; otherwise
     * `Event.Call` follows, up to a step that is over.
     */
    fun startCall(peer: Long, isGroup: Boolean): Boolean
    fun acceptCall()

    /** Also declines or cancels. */
    fun hangUp()

    /**
     * Looks up the pictures of senders in this group who are not friends; an `Event.Inbox` follows if there are
     * new ones. It asks Zalo once per person, so call it as often as needed.
     */
    fun loadSenderPictures(groupId: Long)

    /** Call it before `restoreSession`. While on, no picture of a person who is not a friend is looked up or shown. */
    fun setHidesStrangers(on: Boolean)

    /** The address where Firebase reaches this phone. Never log it. */
    fun registerPush(token: String)
    fun unregisterPush()

    /** `content` comes from Firebase, and can hold messages: never log it. */
    fun takePush(content: String)

    /** Off until this turns it on. A phone that takes calls rings for the caller. */
    fun setTakesCalls(on: Boolean)

    // For the threads of the microphone and the earpiece: 20 ms each. `false` while no call is active.
    fun speak(frame: ShortArray): Boolean
    fun listen(frame: ShortArray): Boolean

    // `false` means refused, and then no event follows.
    fun loadMembers(groupId: Long): Boolean
    fun loadOlder(threadId: Long, isGroup: Boolean): Boolean

    /** `replyTo` is the ID of a message with `canReply`, or 0. */
    fun sendText(threadId: Long, isGroup: Boolean, text: String, replyTo: Long = 0): Boolean

    /** For a message with a `file`. One at a time; `Event.DownloadDone` follows unless it is cancelled. */
    fun download(threadId: Long, id: Long, tsMs: Long): Boolean
    fun cancelDownload()

    // The files must stay until `Event.SendDone`. Show the notes about a video or file before these.
    fun sendPhoto(threadId: Long, isGroup: Boolean, path: String): Boolean
    fun sendFile(threadId: Long, isGroup: Boolean, path: String, name: String): Boolean

    /** `poster` is a picture of one frame, and the size is the upright one. */
    fun sendVideo(
        threadId: Long, isGroup: Boolean, path: String, poster: String, width: Int, height: Int, durationMs: Long,
    ): Boolean
    fun sendSticker(threadId: Long, isGroup: Boolean, id: Int, pack: Int, kind: Int): Boolean

    /**
     * Asks Zalo to remove a message with `canRecall` for everyone. Answered by `Event.ChangeDone`. Ask
     * the user first: it cannot be undone.
     */
    fun recall(threadId: Long, id: Long): Boolean

    /**
     * Puts one of `REACTIONS` in `Chat.kt` on a message with `canReply`, or takes the user's own back. Answered by
     * `Event.ChangeDone`.
     */
    fun react(threadId: Long, id: Long, emoji: String, on: Boolean): Boolean

    /** Only for the packs in the last `Event.StickerPacks`. */
    fun loadStickerPack(pack: Int): Boolean
    fun loadStickerPacks()

    /** Answered by an `Event.Picture` with the same address and size. */
    fun loadPicture(url: String, maxSize: Int)
}
