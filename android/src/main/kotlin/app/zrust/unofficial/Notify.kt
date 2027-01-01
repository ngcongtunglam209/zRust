package app.zrust.unofficial

import android.Manifest
import android.app.KeyguardManager
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.NotificationManager.Policy
import android.app.PendingIntent
import android.app.Person
import android.app.RemoteInput
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.graphics.drawable.Icon
import android.os.Build
import android.os.Handler
import android.os.PowerManager
import android.os.SystemClock
import android.provider.Settings
import android.util.Log
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.RequestPermission
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.selection.toggleable
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.content.edit

/** How the end of a reply changes the notifications. */
data class ReplyEnd(val title: String, val removesMessage: Boolean, val warns: Boolean)

/** Notifications for new messages: the user's choices, which messages are new, and replies to them. */
class NotifyState(private val notifier: Notifier?) {
    /** Off until the user turns it on, because friends may then see them as online. */
    var on by mutableStateOf(notifier?.on == true)
        private set
    var hideText by mutableStateOf(notifier?.hideText == true)
        private set

    /** The user wants notifications, but Android does not allow them. */
    var blocked by mutableStateOf(false)
        private set

    /** The time of each conversation's newest message, or null before the first load. */
    private var known: Map<Long, Long>? = null
    private var knownUpTo = 0L

    /** The reply that is being sent. `covered` when a newer message has taken the place it was typed in. */
    private class Reply(val id: Long, val title: String, var covered: Boolean = false)
    private var reply: Reply? = null

    /** Call before asking for the permission: Android can end the process then, and no answer comes. */
    fun wantOn() {
        notifier?.on = true
    }

    fun turnOn(value: Boolean, signedIn: Boolean) {
        on = value
        notifier?.on = value
        if (!value) notifier?.clear() // without the connection a reply cannot be sent
        refresh(signedIn)
    }

    fun hideText(value: Boolean) {
        hideText = value
        notifier?.hideText = value
        if (value) notifier?.clear() // they show what is to be hidden
    }

    /**
     * A push can start the process, and then the first load brings the news. Ten seconds are left for
     * the way through Zalo and Google.
     */
    fun pushed(sentAtMs: Long) {
        if (known != null) return
        known = emptyMap()
        knownUpTo = sentAtMs - 10_000
    }

    fun refresh(signedIn: Boolean) {
        val allowed = notifier?.allowed() == true
        blocked = on && !allowed
        notifier?.takePushes(on && allowed && signedIn)
    }

    fun onEvent(event: Event, isOnScreen: (Long) -> Boolean) {
        when (event) {
            is Event.Inbox -> {
                val new = news(event.conversations).filterNot { isOnScreen(it.id) }
                notifier?.keepUnread(event.conversations.filter { it.unread })
                if (on) {
                    for (conversation in new) {
                        reply?.let { if (it.id == conversation.id) it.covered = true }
                        notifier?.show(conversation)
                    }
                }
            }
            is Event.SendDone -> replyEnded(event, isOnScreen)?.let { show(it, event) }
            Event.Connected -> notifier?.connected(true)
            is Event.LiveDown -> notifier?.connected(!event.on)
            is Event.SignedIn, Event.SignedOut -> {
                known = null
                reply = null
                notifier?.clear()
                refresh(event is Event.SignedIn)
            }
            else -> {}
        }
    }

    fun opened(id: Long) {
        notifier?.cancel(id)
    }

    /** Otherwise the user would keep waiting for notifications that do not come any more. */
    fun sessionOver() {
        notifier?.sessionOver()
    }

    /** A reply can come in a new process. That has to stay, because the draft is only in memory. */
    fun stayForReply() {
        notifier?.connectFor(30_000)
    }

    fun replying(id: Long, title: String) {
        reply = Reply(id, title)
    }

    /** The core did not take the reply. */
    fun refused(title: String, event: Event.SendDone, isOnScreen: (Long) -> Boolean) =
        show(ReplyEnd(title, removesMessage = true, warns = !isOnScreen(event.threadId)), event)

    /** Null if it was no reply. On screen the app itself says that a message was not sent. */
    fun replyEnded(event: Event.SendDone, isOnScreen: (Long) -> Boolean): ReplyEnd? {
        val ended = reply?.takeIf { it.id == event.threadId } ?: return null
        reply = null
        return ReplyEnd(ended.title, !ended.covered, event.error != null && !isOnScreen(event.threadId))
    }

    private fun show(end: ReplyEnd, event: Event.SendDone) {
        if (end.removesMessage) notifier?.replied(event.threadId, event.error == null)
        if (end.warns) notifier?.notSent(event.threadId, end.title, event.text, event.error.orEmpty())
    }

    /**
     * The unread, not muted conversations with a newer message than before. The first load only shows
     * where to start: what it brings is no news, and neither is an old conversation that it missed.
     */
    fun news(conversations: List<Conversation>): List<Conversation> {
        val before = known
        known = before.orEmpty() + conversations.associate { it.id to it.lastTsMs }
        if (before == null) {
            knownUpTo = conversations.maxOfOrNull { it.lastTsMs } ?: 0
            return emptyList()
        }
        return conversations.filter { it.unread && !it.muted && it.lastTsMs > (before[it.id] ?: knownUpTo) }
    }
}

private const val MESSAGES = "messages"
private const val WAITING = "waiting"
private const val WAITING_ID = 1
private const val MESSAGE_ID = 2 // with the conversation as its tag
private const val NOT_SENT_ID = 3 // the same
private const val SESSION_OVER_ID = 4
private const val CALLS = "calls"
private const val CALL_ID = 5
private const val INCOMING = "incoming_calls"
private const val INCOMING_ID = 6
private const val REPLY = "reply"
private const val IS_GROUP = "is_group"
private const val TITLE = "title"
private const val WAIT_MS = "wait_ms"

/** Android's side of `NotifyState`. */
class Notifier(private val context: Context) {
    private val manager = context.getSystemService(NotificationManager::class.java)
    private val settings = context.getSharedPreferences("notifications", Context.MODE_PRIVATE)
    private val main = Handler(context.mainLooper)
    private var isConnected = true
    private var isWaiting = false
    private var takesPushes: Boolean? = null

    /** Conversations whose notification only says how the reply ended, and goes in a moment. */
    private val leaving = HashSet<Long>()

    var on
        get() = settings.getBoolean("on", false)
        set(value) = settings.edit { putBoolean("on", value) }
    var hideText
        get() = settings.getBoolean("hide_text", false)
        set(value) = settings.edit { putBoolean("hide_text", value) }

    fun allowed() = manager.areNotificationsEnabled()

    /**
     * Asks once for each process and account. The next time the app is opened tries again after a failure. Stops once
     * for each process too, so that what failed without a network is done at the next start.
     */
    fun takePushes(on: Boolean) {
        if (!on) context.stopService(Intent(context, WaitService::class.java))
        if (on && takesPushes != true) {
            askForPushes(context) { token ->
                main.post { if (token == null) takesPushes = false else (context as ZrustApp).state.core.registerPush(token) }
            }
        }
        if (!on && takesPushes != false) {
            stopPushes(context) { main.post { (context as ZrustApp).state.core.unregisterPush() } }
        }
        takesPushes = on
    }

    /** Keeps the phone awake and connected for that long. Throws nothing if Android does not allow it now. */
    fun connectFor(ms: Long) {
        try {
            context.startForegroundService(Intent(context, WaitService::class.java).putExtra(WAIT_MS, ms))
        } catch (error: IllegalStateException) {
            Log.w("zrust", "Android does not let zrust connect now", error)
        }
    }

    /** Shows the permanent notice in place of any other. Throws if Android does not allow it now. */
    fun startWaiting(service: Service) {
        service.startForeground(WAITING_ID, waiting())
        isWaiting = true
    }

    /** Shows that a call is going on, without saying with whom. Throws if Android does not allow it now. */
    fun startCall(service: Service) {
        val notice = builder(CALLS, R.string.calls, NotificationManager.IMPORTANCE_LOW)
            .setContentTitle(context.getString(R.string.call_going_on))
            .setContentIntent(callScreen())
            .setCategory(Notification.CATEGORY_CALL)
            .setOngoing(true)
            .addAction(Notification.Action.Builder(null as Icon?, context.getString(R.string.call_hang_up), hangUp()).build())
            .build()
        service.startForeground(CALL_ID, notice)
    }

    private fun hangUp() = PendingIntent.getService(
        context, 0, Intent(context, CallService::class.java).setAction(HANG_UP), PendingIntent.FLAG_IMMUTABLE,
    )

    private fun callScreen(action: String? = null): PendingIntent {
        val open = Intent(context, CallActivity::class.java).setAction(action).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        return PendingIntent.getActivity(context, 0, open, PendingIntent.FLAG_IMMUTABLE)
    }

    /** `AndroidPhone` makes the sound. On a locked phone Android opens the call screen by itself. */
    fun ringing(caller: String) {
        fun notice(name: String) = builder(INCOMING, R.string.incoming_calls, NotificationManager.IMPORTANCE_HIGH, silent = true)
            .setContentTitle(name)
            .setContentText(context.getString(R.string.call_incoming))
            .setContentIntent(callScreen())
            .setFullScreenIntent(callScreen(), true)
            .setCategory(Notification.CATEGORY_CALL)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setTimeoutAfter(65_000) // if the process ends. The core stops ringing after 60 seconds.
            .apply {
                if (Build.VERSION.SDK_INT >= 31) {
                    val person = Person.Builder().setName(name).build()
                    setStyle(Notification.CallStyle.forIncomingCall(person, hangUp(), callScreen(ACCEPT)))
                } else {
                    addAction(Notification.Action.Builder(null as Icon?, context.getString(R.string.call_decline), hangUp()).build())
                    addAction(Notification.Action.Builder(null as Icon?, context.getString(R.string.call_accept), callScreen(ACCEPT)).build())
                }
            }
        val hidden = notice(context.getString(R.string.call_going_on)).build()
        val shown = if (hideText) hidden else {
            notice(caller).setVisibility(Notification.VISIBILITY_PRIVATE).setPublicVersion(hidden).build()
        }
        manager.notify(INCOMING_ID, shown)
    }

    fun stopRinging() {
        manager.cancel(INCOMING_ID)
    }

    /** Whether `CallActivity` may name the caller: as the notifications do, or if the user could open zrust anyway. */
    fun showsCaller(appLock: Boolean): Boolean {
        val isLocked = context.getSystemService(KeyguardManager::class.java).isDeviceLocked
        if (hideText) return !isLocked && !appLock
        // Android's own switch for what notifications show there. It has no public name.
        return !isLocked || Settings.Secure.getInt(context.contentResolver, "lock_screen_allow_private_notifications", 0) == 1
    }

    /** What Do Not Disturb says about calls from anyone, because zrust cannot tell Android who calls. */
    fun letsCallsRing() = when (manager.currentInterruptionFilter) {
        NotificationManager.INTERRUPTION_FILTER_ALL, NotificationManager.INTERRUPTION_FILTER_UNKNOWN -> true
        NotificationManager.INTERRUPTION_FILTER_PRIORITY -> Build.VERSION.SDK_INT >= 30 && manager.consolidatedNotificationPolicy.run {
            priorityCategories and Policy.PRIORITY_CATEGORY_CALLS != 0 && priorityCallSenders == Policy.PRIORITY_SENDERS_ANY
        }
        else -> false
    }

    fun stoppedWaiting() {
        isWaiting = false
    }

    fun connected(on: Boolean) {
        if (isConnected == on) return
        isConnected = on
        if (isWaiting) manager.notify(WAITING_ID, waiting())
    }

    private fun waiting() = builder(WAITING, R.string.waiting_channel, NotificationManager.IMPORTANCE_LOW)
        .setContentTitle(context.getString(if (isConnected) R.string.waiting else R.string.waiting_offline))
        .setOngoing(true)
        .build()

    /** `quietly` changes a notification that is already there. */
    fun show(conversation: Conversation, quietly: Boolean = false) {
        fun message() = builder(MESSAGES, R.string.messages, NotificationManager.IMPORTANCE_HIGH)
            .setOnlyAlertOnce(quietly)
            .setCategory(Notification.CATEGORY_MESSAGE)
            .setWhen(conversation.lastTsMs)
            .setShowWhen(true)
            .setAutoCancel(true)
        val hidden = message().setContentTitle(context.getString(R.string.new_message)).build()
        val shown = if (hideText) hidden else {
            message()
                .setContentTitle(conversation.title)
                .setContentText(text(conversation))
                .setVisibility(Notification.VISIBILITY_PRIVATE)
                .setPublicVersion(hidden)
                .addAction(replyTo(conversation)) // not to a hidden one: nobody could see who gets it
                .build()
        }
        leaving -= conversation.id
        manager.notify(conversation.id.toString(), MESSAGE_ID, shown)
    }

    private fun text(conversation: Conversation): String {
        val sender = conversation.messages.lastOrNull { !it.fromMe }?.sender.orEmpty()
        return if (sender.isEmpty()) conversation.preview else "$sender: ${conversation.preview}"
    }

    private fun replyTo(conversation: Conversation): Notification.Action {
        val intent = Intent(context, ReplyReceiver::class.java)
            .setAction(conversation.id.toString()) // extras alone would not keep two conversations apart
            .putExtra(IS_GROUP, conversation.isGroup)
            .putExtra(TITLE, conversation.title)
        // Mutable, because Android puts the typed text into it.
        val mutable = if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0
        val send = PendingIntent.getBroadcast(context, 0, intent, PendingIntent.FLAG_UPDATE_CURRENT or mutable)
        val name = context.getString(R.string.reply)
        return Notification.Action.Builder(null as Icon?, name, send)
            .addRemoteInput(RemoteInput.Builder(REPLY).setLabel(name).build())
            .setAllowGeneratedReplies(false)
            .apply { if (Build.VERSION.SDK_INT >= 31) setAuthenticationRequired(true) }
            .build()
    }

    /** Android shows that a reply is being sent until the notification changes. */
    fun replied(id: Long, sent: Boolean) {
        val end = builder(MESSAGES, R.string.messages, NotificationManager.IMPORTANCE_HIGH)
            .setContentTitle(context.getString(if (sent) R.string.reply_sent else R.string.reply_not_sent))
            .setOnlyAlertOnce(true)
            .build()
        manager.notify(id.toString(), MESSAGE_ID, end)
        leaving += id
        // Android keeps a notification that is removed within half a second of the reply.
        main.postDelayed({ if (leaving.remove(id)) manager.cancel(id.toString(), MESSAGE_ID) }, 1000)
    }

    fun notSent(id: Long, title: String, text: String, error: String) {
        fun notice() = builder(MESSAGES, R.string.messages, NotificationManager.IMPORTANCE_HIGH).setAutoCancel(true)
        val hidden = notice().setContentTitle(context.getString(R.string.reply_not_sent)).build()
        val shown = if (hideText) hidden else {
            val draft = context.getString(R.string.kept_as_draft, text)
            notice()
                .setContentTitle(context.getString(R.string.reply_not_sent_to, title))
                .setContentText(error)
                .setStyle(Notification.BigTextStyle().bigText("$error\n$draft"))
                .setVisibility(Notification.VISIBILITY_PRIVATE)
                .setPublicVersion(hidden)
                .build()
        }
        manager.notify(id.toString(), NOT_SENT_ID, shown)
    }

    fun sessionOver() {
        val text = context.getString(R.string.session_over_note)
        val notice = builder(MESSAGES, R.string.messages, NotificationManager.IMPORTANCE_HIGH)
            .setContentTitle(context.getString(R.string.session_over))
            .setContentText(text)
            .setStyle(Notification.BigTextStyle().bigText(text))
            .setAutoCancel(true)
            .build()
        manager.notify(SESSION_OVER_ID, notice)
    }

    fun cancel(id: Long) {
        manager.cancel(id.toString(), MESSAGE_ID)
        manager.cancel(id.toString(), NOT_SENT_ID)
    }

    /** Removes the notifications of other conversations, and takes the text of recalled messages out of these. */
    fun keepUnread(unread: List<Conversation>) {
        // Asks Android what is there, because notifications outlive the process.
        for (shown in manager.activeNotifications) {
            val id = shown.tag?.toLongOrNull()
            if (shown.id != MESSAGE_ID || id in leaving) continue
            val conversation = unread.find { it.id == id }
            val text = shown.notification.extras.getCharSequence(Notification.EXTRA_TEXT)?.toString()
            when {
                conversation == null -> manager.cancel(shown.tag, MESSAGE_ID)
                // A hidden one has no text.
                text != null && text != text(conversation) -> show(conversation, quietly = true)
            }
        }
    }

    fun clear() {
        manager.cancel(SESSION_OVER_ID)
        for (shown in manager.activeNotifications) shown.tag?.toLongOrNull()?.let(::cancel)
    }

    private fun builder(channel: String, name: Int, importance: Int, silent: Boolean = false): Notification.Builder {
        val described = NotificationChannel(channel, context.getString(name), importance)
        if (silent) described.setSound(null, null)
        manager.createNotificationChannel(described)
        val open = Intent(context, MainActivity::class.java)
        return Notification.Builder(context, channel)
            .setSmallIcon(R.drawable.ic_message)
            .setContentIntent(PendingIntent.getActivity(context, 0, open, PendingIntent.FLAG_IMMUTABLE))
    }
}

/**
 * Keeps the phone awake and the chat connection open for a moment after a push or for a reply. Android
 * demands a notice in return, and shows it only when this takes longer than ten seconds.
 */
class WaitService : Service() {
    private val app get() = application as ZrustApp
    private var core: Core? = null
    private val main by lazy { Handler(mainLooper) }
    private val awake by lazy {
        getSystemService(PowerManager::class.java).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "zrust:push")
            .apply { setReferenceCounted(false) }
    }
    private var until = 0L

    override fun onBind(intent: Intent?) = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        try {
            app.notifier.startWaiting(this)
        } catch (_: IllegalStateException) {
            stopSelf()
            return START_NOT_STICKY
        }
        // Reading the state starts the core if this is a new process.
        if (app.state.account == null) {
            stopSelf()
            return START_NOT_STICKY
        }
        core = app.state.core.also { it.setStayConnected(true) }
        val now = SystemClock.elapsedRealtime()
        until = maxOf(until, now + (intent?.getLongExtra(WAIT_MS, 0) ?: 0))
        awake.acquire(until - now)
        main.removeCallbacksAndMessages(null)
        main.postDelayed(::stopSelf, until - now)
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        main.removeCallbacksAndMessages(null)
        awake.release()
        app.notifier.stoppedWaiting()
        core?.setStayConnected(false)
    }
}

/** Gets the text typed into a notification. */
class ReplyReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val id = intent.action?.toLongOrNull() ?: return
        val text = RemoteInput.getResultsFromIntent(intent)?.getCharSequence(REPLY)?.toString() ?: return
        val app = context.applicationContext as ZrustApp
        app.state.reply(
            id, intent.getBooleanExtra(IS_GROUP, false), intent.getStringExtra(TITLE).orEmpty(), text.trim(),
            refusal = context.getString(R.string.reply_refused),
        )
    }
}

/** The part of the settings about notifications. */
@Composable
fun NotifySettings(state: AppState) {
    val notify = state.notify
    // Whatever the user answers, `turnOn` asks Android what is allowed now.
    val ask = rememberLauncherForActivityResult(RequestPermission()) { notify.turnOn(true, state.account != null) }
    Setting(stringResource(R.string.notify_on), stringResource(R.string.notify_note), notify.on) {
        if (it) {
            notify.wantOn()
            ask.launch(Manifest.permission.POST_NOTIFICATIONS)
        } else {
            notify.turnOn(false, true)
        }
    }
    if (notify.blocked) Text(stringResource(R.string.notify_blocked), color = MaterialTheme.colorScheme.error)
    if (notify.on) {
        Setting(
            stringResource(R.string.notify_hide), stringResource(R.string.notify_hide_note), notify.hideText, notify::hideText,
        )
    }
}

/** A switch with its name and an explanation, which TalkBack reads as one. */
@Composable
fun Setting(name: String, note: String, on: Boolean, onChange: (Boolean) -> Unit) {
    Row(
        Modifier.fillMaxWidth().heightIn(min = 48.dp).toggleable(on, role = Role.Switch, onValueChange = onChange),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(name, fontSize = 17.sp)
            Text(note, color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 14.sp)
        }
        Switch(on, onCheckedChange = null)
    }
}
