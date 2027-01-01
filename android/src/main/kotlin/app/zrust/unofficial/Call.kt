package app.zrust.unofficial

import android.Manifest
import android.text.format.DateUtils
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.RequestPermission
import androidx.annotation.StringRes
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.FilledIconButton
import androidx.compose.material3.FilledIconToggleButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButtonDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.delay

/** What a call is doing, in words for an outgoing and an incoming one. The names are those in `src/events.rs`. */
enum class CallStep(@StringRes val outgoing: Int, @StringRes val incoming: Int = outgoing) {
    CONNECTING(R.string.calling, R.string.call_connecting),
    RINGING(R.string.call_ringing, R.string.call_incoming),
    ACTIVE(R.string.call_active),
    HUNG_UP(R.string.call_ended),
    THEY_HUNG_UP(R.string.call_they_hung_up),
    DECLINED(R.string.call_declined),
    BUSY(R.string.call_busy),
    NO_ANSWER(R.string.call_no_answer),
    LOST(R.string.call_lost),
    FAILED(R.string.call_failed),
    DISCONNECTED(R.string.call_disconnected);

    /** It says why the call ended. */
    val isOver get() = this > ACTIVE
}

/** The one voice call there can be. */
class CallState(
    private val core: Core,
    private val phone: CallPhone?,
    private val isOnScreen: () -> Boolean,
    private val nameOf: (Long) -> String,
) {
    /** Stays after its end, to say why, until the user closes it. */
    var call by mutableStateOf<Event.Call?>(null)
        private set

    /** Whether this phone takes calls. Off until the user turns it on. */
    var takesCalls by mutableStateOf(phone?.takesCalls == true)
        private set

    var muted by mutableStateOf(false)
        private set
    var loudspeaker by mutableStateOf(false)
        private set

    /** The user did not allow the microphone, and there is no call without it. */
    var needsMicrophone by mutableStateOf(false)
        private set

    /** The `System.nanoTime()` at which the two were connected. */
    var activeSince by mutableStateOf<Long?>(null)
        private set

    fun takeCalls(on: Boolean) {
        takesCalls = on
        phone?.takesCalls = on
        core.setTakesCalls(on)
    }

    /** `allowed` is the answer about the microphone, during which a call can have come in. */
    fun start(peer: Long, allowed: Boolean) {
        if (call != null) return
        needsMicrophone = !allowed
        when {
            !allowed -> call = Event.Call(peer, outgoing = true, CallStep.FAILED)
            core.startCall(peer, isGroup = false) -> phone?.begin()
            else -> call = Event.Call(peer, outgoing = true, CallStep.DISCONNECTED)
        }
    }

    /** The phone goes on ringing if the microphone is not allowed. */
    fun accept(allowed: Boolean) {
        val ringing = call?.takeIf { it.step == CallStep.RINGING } ?: return
        needsMicrophone = !allowed
        if (!allowed) return
        call = ringing.copy(step = CallStep.CONNECTING) // before the core says so, or leaving a screen now would ring again
        phone?.begin()
        core.acceptCall()
    }

    /** Declines, cancels or ends the call. */
    fun hangUp() {
        if (isComingIn) {
            // At once, whatever Zalo does. Any other call needs the connection until Zalo knows.
            call = null
            phone?.end()
        }
        core.hangUp()
    }

    private val isComingIn get() = call?.run { !outgoing && step == CallStep.RINGING } == true

    /** Rings for an incoming call, with a notification while the user does not see its screen. */
    fun announce() {
        if (isComingIn) phone?.announce(nameOf(call!!.peer), isOnScreen())
    }

    fun mute(on: Boolean) {
        muted = on
        phone?.mute(on)
    }

    fun useLoudspeaker(on: Boolean) {
        loudspeaker = on
        phone?.loudspeaker(on)
    }

    /** Leaves the screen of a call that is over. One that is not over stays. */
    fun close() {
        if (call?.step?.isOver == true) call = null
    }

    fun onEvent(event: Event) {
        when (event) {
            is Event.Call -> {
                // Whoever hangs up knows why it ended.
                call = event.takeUnless { it.step == CallStep.HUNG_UP }
                needsMicrophone = false
                if (event.step.isOver) {
                    release()
                } else if (event.step == CallStep.ACTIVE && activeSince == null) {
                    activeSince = System.nanoTime()
                    phone?.talk()
                } else if (event.step == CallStep.RINGING && event.outgoing) {
                    phone?.ring()
                }
                announce()
            }
            Event.SignedOut -> {
                call = null
                takeCalls(false)
                release()
            }
            else -> {}
        }
    }

    private fun release() {
        muted = false
        loudspeaker = false
        activeSince = null
        phone?.end()
    }
}

/** Asks for the microphone if Android has to. `onAnswer` gets whether zrust may use it. */
@Composable
fun askMicrophone(onAnswer: (Boolean) -> Unit): () -> Unit {
    val ask = rememberLauncherForActivityResult(RequestPermission(), onAnswer)
    return { ask.launch(Manifest.permission.RECORD_AUDIO) }
}

/** Covers every other screen during a call. Without `showsWho` it does not say with whom. */
@Composable
fun CallScreen(state: AppState, call: Event.Call, showsWho: Boolean = true) {
    val calls = state.calls
    // Back never ends a call, which only the buttons do.
    BackHandler(onBack = calls::close)
    val name = if (showsWho) state.nameOf(call.peer) else stringResource(R.string.call_going_on)
    Column(
        Modifier
            .fillMaxSize()
            .background(Brush.verticalGradient(listOf(Color(0xFF1A2A3A), Color(0xFF0D1520), Color(0xFF080D14))))
            .screenPadding()
            .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Bottom))
            .padding(24.dp),
    ) {
        Column(
            Modifier.weight(1f).fillMaxWidth().verticalScroll(rememberScrollState()),
            verticalArrangement = Arrangement.spacedBy(12.dp, Alignment.CenterVertically),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Avatar(name, picture = loaded(state.pictures, if (showsWho) state.avatarOf(call.peer) else ""), size = 120.dp)
            Text(
                name,
                Modifier.semantics { heading() },
                color = Color.White,
                fontSize = 26.sp,
                lineHeight = 32.sp,
                fontWeight = FontWeight.Bold,
                textAlign = TextAlign.Center,
            )
            Text(
                stringResource(call.step.run { if (call.outgoing) outgoing else incoming }),
                Modifier.semantics { liveRegion = LiveRegionMode.Polite },
                color = Color.White.copy(alpha = 0.72f),
                fontSize = 16.sp,
                textAlign = TextAlign.Center,
            )
            calls.activeSince?.let { Elapsed(it) }
            val problem = if (calls.needsMicrophone) stringResource(R.string.call_needs_microphone) else call.refusal
            if (problem.isNotEmpty()) {
                Text(
                    problem,
                    Modifier.semantics { liveRegion = LiveRegionMode.Polite },
                    color = Color(0xFFFF6961),
                    textAlign = TextAlign.Center,
                )
            }
        }
        Row(Modifier.fillMaxWidth().padding(bottom = 12.dp), horizontalArrangement = Arrangement.SpaceEvenly) {
            val red = Color(0xFFFF3B30)
            val green = Color(0xFF34C759)
            when {
                call.step.isOver ->
                    CallButton(Symbols.close, stringResource(R.string.close), Color.White.copy(alpha = 0.22f), calls::close)
                call.outgoing && call.step < CallStep.ACTIVE ->
                    CallButton(Symbols.close, stringResource(R.string.cancel), red, calls::hangUp)
                call.step == CallStep.RINGING -> {
                    CallButton(Symbols.close, stringResource(R.string.call_decline), red, calls::hangUp)
                    CallButton(Symbols.call, stringResource(R.string.call_accept), green, askMicrophone(calls::accept))
                }
                call.step < CallStep.ACTIVE -> CallButton(Symbols.close, stringResource(R.string.call_hang_up), red, calls::hangUp)
                else -> {
                    val microphone = if (calls.muted) Symbols.microphoneOff else Symbols.microphone
                    CallSwitch(microphone, stringResource(R.string.call_mute), calls.muted, calls::mute)
                    CallButton(Symbols.close, stringResource(R.string.call_hang_up), red, calls::hangUp)
                    CallSwitch(Symbols.loudspeaker, stringResource(R.string.call_loudspeaker), calls.loudspeaker, calls::useLoudspeaker)
                }
            }
        }
    }
}

/** How long the call has lasted. No live region, or TalkBack would read every second. */
@Composable
private fun Elapsed(since: Long) {
    fun seconds() = (System.nanoTime() - since) / 1_000_000_000
    val seconds by produceState(seconds(), since) {
        while (true) {
            delay(1000)
            value = seconds()
        }
    }
    Text(DateUtils.formatElapsedTime(seconds), color = Color.White.copy(alpha = 0.85f), fontSize = 18.sp, fontWeight = FontWeight.Medium)
}

@Composable
private fun CallButton(icon: ImageVector, name: String, color: Color, onClick: () -> Unit) = Named(name) {
    FilledIconButton(
        onClick,
        Modifier.size(66.dp),
        colors = IconButtonDefaults.filledIconButtonColors(color, Color.White),
    ) { Icon(icon, name) }
}

@Composable
private fun CallSwitch(icon: ImageVector, name: String, on: Boolean, onChange: (Boolean) -> Unit) = Named(name) {
    FilledIconToggleButton(
        on,
        onChange,
        Modifier.size(66.dp),
        colors = IconButtonDefaults.filledIconToggleButtonColors(
            containerColor = Color.White.copy(alpha = 0.16f),
            contentColor = Color.White,
            checkedContainerColor = Color.White,
            checkedContentColor = Color(0xFF0D1520),
        ),
    ) { Icon(icon, name) }
}

/** The text below names the button, so TalkBack reads it only there. */
@Composable
private fun Named(name: String, button: @Composable () -> Unit) {
    Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(8.dp)) {
        button()
        Text(name, Modifier.clearAndSetSemantics {}, color = Color.White.copy(alpha = 0.85f), fontSize = 13.sp)
    }
}

private fun AppState.avatarOf(id: Long) = friends.avatar(id).ifEmpty {
    inbox.conversations.find { !it.isGroup && it.id == id }?.avatar.orEmpty()
}

fun AppState.nameOf(id: Long) = inbox.conversations.find { !it.isGroup && it.id == id }?.title
    ?: chat.newChats[id]?.title
    ?: friends.list?.find { it.id == id }?.name
    ?: UNKNOWN_CONTACT

@Composable
fun CallSettings(state: AppState) {
    val calls = state.calls
    // Now, because a locked phone would ask for its PIN before the question. The answer can still change at the first call.
    val turnOn = askMicrophone { calls.takeCalls(true) }
    Setting(stringResource(R.string.call_take), stringResource(R.string.call_take_note), calls.takesCalls) {
        if (it) turnOn() else calls.takeCalls(false)
    }
    // Off screen only `WaitService` holds the connection.
    if (calls.takesCalls && (!state.notify.on || state.notify.blocked)) Text(stringResource(R.string.call_only_on_screen))
}
