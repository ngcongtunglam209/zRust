package app.zrust.unofficial

import android.Manifest
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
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

/** Notifications for new messages: the user's choices, and which messages are new. */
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

    fun turnOn(value: Boolean, signedIn: Boolean) {
        on = value
        notifier?.on = value
        refresh(signedIn)
    }

    fun hideText(value: Boolean) {
        hideText = value
        notifier?.hideText = value
        if (value) notifier?.clear() // they show what is to be hidden
    }

    /** Starts or ends the service. Android allows the start only while the app is on screen. */
    fun refresh(signedIn: Boolean) {
        val allowed = notifier?.allowed() == true
        blocked = on && !allowed
        notifier?.keepWaiting(on && allowed && signedIn)
    }

    fun onEvent(event: Event, isOnScreen: (Long) -> Boolean) {
        when (event) {
            is Event.Inbox -> {
                val new = news(event.conversations).filterNot { isOnScreen(it.id) }
                notifier?.keepOnly(event.conversations.filter { it.unread }.map { it.id })
                if (on) new.forEach { notifier?.show(it) }
            }
            Event.Connected -> notifier?.connected(true)
            is Event.LiveDown -> notifier?.connected(!event.on)
            is Event.SignedIn, Event.SignedOut -> {
                known = null
                notifier?.clear()
                refresh(event is Event.SignedIn)
            }
            else -> {}
        }
    }

    fun opened(id: Long) {
        notifier?.cancel(id)
    }

    /**
     * The unread conversations with a newer message than before. The first load only shows where to
     * start: what it brings is no news, and neither is an old conversation that it missed.
     */
    fun news(conversations: List<Conversation>): List<Conversation> {
        val before = known
        known = before.orEmpty() + conversations.associate { it.id to it.lastTsMs }
        if (before == null) {
            knownUpTo = conversations.maxOfOrNull { it.lastTsMs } ?: 0
            return emptyList()
        }
        return conversations.filter { it.unread && it.lastTsMs > (before[it.id] ?: knownUpTo) }
    }
}

private const val MESSAGES = "messages"
private const val WAITING = "waiting"
private const val WAITING_ID = 1
private const val MESSAGE_ID = 2 // with the conversation as its tag

/** Android's side of `NotifyState`. */
class Notifier(private val context: Context) {
    private val manager = context.getSystemService(NotificationManager::class.java)
    private val settings = context.getSharedPreferences("notifications", Context.MODE_PRIVATE)
    private var isConnected = true
    private var isWaiting = false

    var on
        get() = settings.getBoolean("on", false)
        set(value) = settings.edit { putBoolean("on", value) }
    var hideText
        get() = settings.getBoolean("hide_text", false)
        set(value) = settings.edit { putBoolean("hide_text", value) }

    fun allowed() = manager.areNotificationsEnabled()

    fun keepWaiting(wait: Boolean) {
        val service = Intent(context, WaitService::class.java)
        try {
            if (wait) context.startService(service) else context.stopService(service)
        } catch (_: IllegalStateException) {
            // The app left the screen again. The next time it is opened comes here too.
        }
    }

    /** Shows the permanent notice in place of any other. Throws if Android does not allow it now. */
    fun startWaiting(service: Service) {
        service.startForeground(WAITING_ID, waiting())
        isWaiting = true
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

    fun show(conversation: Conversation) {
        fun message() = builder(MESSAGES, R.string.messages, NotificationManager.IMPORTANCE_HIGH)
            .setCategory(Notification.CATEGORY_MESSAGE)
            .setWhen(conversation.lastTsMs)
            .setShowWhen(true)
            .setAutoCancel(true)
        val hidden = message().setContentTitle(context.getString(R.string.new_message)).build()
        val shown = if (hideText) hidden else {
            val sender = conversation.messages.lastOrNull()?.sender.orEmpty()
            message()
                .setContentTitle(conversation.title)
                .setContentText(if (sender.isEmpty()) conversation.preview else "$sender: ${conversation.preview}")
                .setVisibility(Notification.VISIBILITY_PRIVATE)
                .setPublicVersion(hidden)
                .build()
        }
        manager.notify(conversation.id.toString(), MESSAGE_ID, shown)
    }

    fun cancel(id: Long) = manager.cancel(id.toString(), MESSAGE_ID)

    /** Asks Android what is there, because notifications outlive the process. */
    fun keepOnly(ids: List<Long>) {
        for (shown in manager.activeNotifications) {
            if (shown.id == MESSAGE_ID && shown.tag?.toLongOrNull() !in ids) manager.cancel(shown.tag, MESSAGE_ID)
        }
    }

    fun clear() = keepOnly(emptyList())

    private fun builder(channel: String, name: Int, importance: Int): Notification.Builder {
        manager.createNotificationChannel(NotificationChannel(channel, context.getString(name), importance))
        val open = Intent(context, MainActivity::class.java)
        return Notification.Builder(context, channel)
            .setSmallIcon(R.drawable.ic_message)
            .setContentIntent(PendingIntent.getActivity(context, 0, open, PendingIntent.FLAG_IMMUTABLE))
    }
}

/**
 * Keeps the process, and in it the chat connection, while the app is not on screen. Android demands
 * the permanent notice in return. After ending the process it starts the service again, but may stop
 * it at once, and then there are no notifications until the app is opened.
 */
class WaitService : Service() {
    private val app get() = application as ZrustApp
    private var core: Core? = null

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
        return START_STICKY
    }

    override fun onDestroy() {
        app.notifier.stoppedWaiting()
        core?.setStayConnected(false)
    }
}

/** The part of the account screen about notifications. */
@Composable
fun NotifySettings(state: AppState) {
    val notify = state.notify
    // Whatever the user answers, `turnOn` asks Android what is allowed now.
    val ask = rememberLauncherForActivityResult(RequestPermission()) { notify.turnOn(true, state.account != null) }
    Setting(stringResource(R.string.notify_on), stringResource(R.string.notify_note), notify.on) {
        if (it) ask.launch(Manifest.permission.POST_NOTIFICATIONS) else notify.turnOn(false, true)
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
private fun Setting(name: String, note: String, on: Boolean, onChange: (Boolean) -> Unit) {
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
