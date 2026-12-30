package app.zrust.unofficial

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

    /** The chat connection is open only while the app is visible. */
    fun setVisible(visible: Boolean)

    fun signIn(phone: String, password: String)
    fun toggleChoice(index: Int)
    fun answerQuestion(phone: String, password: String)
    fun answerCaptcha(phone: String, password: String, answer: String)
    fun cancelSignIn()
    fun logOut(deleteMessages: Boolean)

    fun loadMessages()

    /** Reads a file, so not on the main thread. */
    fun backupNeedsCode(): Boolean
    fun restoreBackup(code: String)
    fun markOpened(threadId: Long)

    // `false` means refused, and then no event follows.
    fun loadMembers(groupId: Long): Boolean
    fun loadOlder(threadId: Long, isGroup: Boolean): Boolean
    fun sendText(threadId: Long, isGroup: Boolean, text: String): Boolean

    /** Answered by an `Event.Picture` with the same address and size. */
    fun loadPicture(url: String, maxSize: Int)
}
