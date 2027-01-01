package app.zrust.unofficial

import android.annotation.SuppressLint
import android.app.Service
import android.content.Context
import android.content.Intent
import android.media.AudioAttributes
import android.media.AudioDeviceInfo
import android.media.AudioFocusRequest
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioRecord
import android.media.AudioTrack
import android.media.MediaRecorder
import android.media.Ringtone
import android.media.RingtoneManager
import android.media.ToneGenerator
import android.os.Build
import android.os.Bundle
import android.os.PowerManager
import android.os.PowerManager.PROXIMITY_SCREEN_OFF_WAKE_LOCK
import android.os.PowerManager.RELEASE_FLAG_WAIT_FOR_NO_PROXIMITY
import android.os.Process
import android.os.VibrationEffect
import android.os.Vibrator
import android.provider.Settings
import android.provider.Settings.System.VIBRATE_WHEN_RINGING
import android.util.Log
import android.view.WindowManager.LayoutParams.FLAG_SHOW_WHEN_LOCKED
import android.view.WindowManager.LayoutParams.FLAG_TURN_SCREEN_ON
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.Surface
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.core.content.edit
import kotlin.concurrent.thread

/** What a call needs from the phone. Every end of a call comes to `end`, more than once if need be. */
interface CallPhone {
    /** The user's switch for taking calls, which outlives the process. */
    var takesCalls: Boolean

    /** Only once the microphone is allowed, and while the app is on screen: Android demands both. */
    fun begin()
    /** Lets the caller hear that the other phone rings, until `talk` or `end`. */
    fun ring()

    /** Rings for an incoming call until `begin` or `end`, with a notification unless it is `onScreen`. */
    fun announce(caller: String, onScreen: Boolean)
    fun talk()
    fun mute(on: Boolean)
    fun loudspeaker(on: Boolean)
    fun end()
}

/** Android's side of `CallState`. */
class AndroidPhone(private val context: Context, private val core: Core, private val notifier: Notifier) : CallPhone {
    private val service = Intent(context, CallService::class.java)
    private val settings = context.getSharedPreferences("calls", Context.MODE_PRIVATE)
    private var sound: CallSound? = null
    private var tone: ToneGenerator? = null
    private val vibrator = context.getSystemService(Vibrator::class.java)
    private var isAnnounced = false
    private val ear = context.getSystemService(PowerManager::class.java).run {
        if (!isWakeLockLevelSupported(PROXIMITY_SCREEN_OFF_WAKE_LOCK)) null
        else newWakeLock(PROXIMITY_SCREEN_OFF_WAKE_LOCK, "zrust:ear").apply { setReferenceCounted(false) }
    }
    private var ringtone: Ringtone? = null

    override var takesCalls
        get() = settings.getBoolean("take", false)
        set(value) = settings.edit { putBoolean("take", value) }

    override fun begin() {
        stopRinging()
        try {
            context.startService(service)
        } catch (_: IllegalStateException) {
            // The app just left the screen, and the call ends with the chat connection.
        }
    }

    override fun ring() {
        if (tone != null) return
        tone = try {
            ToneGenerator(AudioManager.STREAM_VOICE_CALL, ToneGenerator.MAX_VOLUME).apply { startTone(ToneGenerator.TONE_SUP_RINGTONE) }
        } catch (_: RuntimeException) {
            Log.w(TAG, "The ringing tone did not start")
            null
        }
    }

    override fun announce(caller: String, onScreen: Boolean) {
        if (!isAnnounced) startRingtone()
        isAnnounced = true
        if (onScreen) notifier.stopRinging() else notifier.ringing(caller)
        // A push keeps the phone connected for ten seconds only, and the call ends with the connection.
        if (!onScreen) notifier.connectFor(65_000)
    }

    /** As the phone's own calls do, in its ringer mode and with Do Not Disturb. */
    @Suppress("DEPRECATION") // the setting and the vibration, for Android 12 and before
    private fun startRingtone() {
        val audio = context.getSystemService(AudioManager::class.java)
        val mode = audio.ringerMode
        val mayDisturb = notifier.letsCallsRing()
        Log.i(TAG, "This phone rings: ringer mode $mode, allowed by Do Not Disturb: $mayDisturb")
        if (!mayDisturb || audio.mode != AudioManager.MODE_NORMAL) return // or during a call of another app
        val ringing = AudioAttributes.Builder()
            .setUsage(AudioAttributes.USAGE_NOTIFICATION_RINGTONE)
            .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
            .build()
        if (mode == AudioManager.RINGER_MODE_NORMAL) {
            // Null if the user chose none.
            val chosen = RingtoneManager.getActualDefaultRingtoneUri(context, RingtoneManager.TYPE_RINGTONE)
            ringtone = chosen?.let { RingtoneManager.getRingtone(context, it) }?.apply {
                audioAttributes = ringing
                // shortcut: before Android 9 a ringtone that does not repeat by itself plays once, use a MediaPlayer if that matters.
                if (Build.VERSION.SDK_INT >= 28) isLooping = true
                play()
            }
        }
        val vibrates = when (mode) {
            AudioManager.RINGER_MODE_SILENT -> false
            AudioManager.RINGER_MODE_VIBRATE -> true
            // From Android 13 the phone checks its setting by itself.
            else -> Build.VERSION.SDK_INT >= 33 || Settings.System.getInt(context.contentResolver, VIBRATE_WHEN_RINGING, 0) == 1
        }
        if (vibrates) vibrator.vibrate(VibrationEffect.createWaveform(longArrayOf(0, 1000, 1000), 0), ringing)
    }

    private fun stopRinging() {
        tone?.release()
        tone = null
        ringtone?.stop()
        ringtone = null
        if (isAnnounced) vibrator.cancel()
        isAnnounced = false
        notifier.stopRinging()
    }

    override fun talk() {
        stopRinging()
        // The made-up core has no sound, and then nothing here is touched.
        if (sound == null && core.speak(ShortArray(FRAME))) sound = CallSound(context, core)
        atEar(true)
    }

    /** While `on`, the screen is off when something is close to it, so that a cheek presses nothing. */
    private fun atEar(on: Boolean) {
        if (on) ear?.acquire() else ear?.release(RELEASE_FLAG_WAIT_FOR_NO_PROXIMITY)
    }

    override fun mute(on: Boolean) {
        sound?.muted = on
    }

    override fun loudspeaker(on: Boolean) {
        sound?.loudspeaker(on)
        atEar(!on)
    }

    override fun end() {
        stopRinging()
        atEar(false)
        sound?.end()
        sound = null
        context.stopService(service)
    }
}

private const val RATE = 16_000

/** 20 ms, as `FRAME` in `src/sound.rs`. */
private const val FRAME = 320

/**
 * The microphone and the earpiece from here to `end`. The sound goes only between them and the core,
 * never to a file or the log.
 */
private class CallSound(context: Context, private val core: Core) {
    private val audio = context.getSystemService(AudioManager::class.java)
    private val voice = AudioAttributes.Builder()
        .setUsage(AudioAttributes.USAGE_VOICE_COMMUNICATION)
        .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH)
        .build()
    private val focus = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT).setAudioAttributes(voice).build()

    @Volatile
    var muted = false

    @Volatile
    private var ended = false

    init {
        audio.mode = AudioManager.MODE_IN_COMMUNICATION
        audio.requestAudioFocus(focus)
        thread(name = "call microphone") { record() }
        thread(name = "call earpiece") { play() }
    }

    fun loudspeaker(on: Boolean) {
        when {
            Build.VERSION.SDK_INT < 31 -> @Suppress("DEPRECATION") run { audio.isSpeakerphoneOn = on }
            !on -> audio.clearCommunicationDevice()
            else -> audio.availableCommunicationDevices.find { it.type == AudioDeviceInfo.TYPE_BUILTIN_SPEAKER }
                ?.let(audio::setCommunicationDevice)
        }
    }

    /** The threads release the microphone and the earpiece within a frame or two. */
    fun end() {
        ended = true
        loudspeaker(false)
        audio.abandonAudioFocusRequest(focus)
        audio.mode = AudioManager.MODE_NORMAL
    }

    /** Sends silence while muted, or if the microphone fails: Zalo's app ends a call in which nothing arrives. */
    @SuppressLint("MissingPermission") // `CallState` asks before each call; without it there is only silence
    private fun record() {
        Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_AUDIO)
        val format = AudioFormat.ENCODING_PCM_16BIT
        val channel = AudioFormat.CHANNEL_IN_MONO
        val size = maxOf(AudioRecord.getMinBufferSize(RATE, channel, format), 4 * FRAME * Short.SIZE_BYTES)
        // This source has Android's own echo cancelling.
        val recorder = AudioRecord(MediaRecorder.AudioSource.VOICE_COMMUNICATION, RATE, channel, format, size)
        val works = recorder.state == AudioRecord.STATE_INITIALIZED
        if (!works) Log.w(TAG, "The microphone did not open")
        val frame = ShortArray(FRAME)
        try {
            while (!ended) {
                val isRecording = recorder.recordingState == AudioRecord.RECORDSTATE_RECORDING
                if (works && isRecording == muted) if (muted) recorder.stop() else recorder.startRecording()
                val heard = works && !muted && recorder.read(frame, 0, FRAME) == FRAME
                if (!heard || muted) { // muted while it was reading
                    frame.fill(0)
                    Thread.sleep(20)
                }
                if (!core.speak(frame)) break
            }
        } finally {
            recorder.release()
        }
    }

    private fun play() {
        Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_AUDIO)
        val format = AudioFormat.Builder()
            .setSampleRate(RATE)
            .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
            .setChannelMask(AudioFormat.CHANNEL_OUT_MONO)
            .build()
        val least = AudioTrack.getMinBufferSize(RATE, format.channelMask, format.encoding)
        val track = try {
            AudioTrack.Builder()
                .setAudioAttributes(voice)
                .setAudioFormat(format)
                .setBufferSizeInBytes(maxOf(least, 2 * FRAME * Short.SIZE_BYTES))
                .build()
        } catch (_: UnsupportedOperationException) {
            Log.w(TAG, "The earpiece did not open")
            return
        }
        val frame = ShortArray(FRAME)
        try {
            track.play()
            // Writing waits until there is room, which sets the pace.
            while (!ended && core.listen(frame)) if (track.write(frame, 0, FRAME) < 0) {
                Log.w(TAG, "The earpiece stopped")
                break
            }
        } finally {
            track.release()
        }
    }
}

private const val TAG = "zrust call"
const val HANG_UP = "hang up"
const val ACCEPT = "accept"

/**
 * The call alone, for its notifications. Unlike `MainActivity` it opens over a locked phone, and over the
 * app lock, so it must never show anything else.
 */
class CallActivity : ComponentActivity() {
    private val app get() = application as ZrustApp
    private var accepting by mutableStateOf(false)
    private var showsWho by mutableStateOf(false)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        // Later versions read the manifest.
        if (Build.VERSION.SDK_INT < 27) @Suppress("DEPRECATION") window.addFlags(FLAG_SHOW_WHEN_LOCKED or FLAG_TURN_SCREEN_ON)
        if (savedInstanceState == null) onNewIntent(intent)
        val state = app.state
        setContent {
            ZrustTheme {
                val accept = askMicrophone(state.calls::accept)
                // Here the activity is visible, as Android demands for the microphone.
                LaunchedEffect(accepting) {
                    if (accepting) accept()
                    accepting = false
                }
                Surface(Modifier.fillMaxSize()) {
                    val call = state.calls.call
                    if (call != null) CallScreen(state, call, showsWho) else LaunchedEffect(Unit) { finish() }
                }
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        if (intent.action == ACCEPT) accepting = true
    }

    override fun onStart() {
        super.onStart()
        app.state.setCallVisible(true)
    }

    override fun onResume() {
        super.onResume()
        showsWho = app.notifier.showsCaller(appLock = app.state.lock.on)
    }

    override fun onStop() {
        super.onStop()
        if (!isChangingConfigurations) app.state.setCallVisible(false)
    }
}

/**
 * Keeps the process, the microphone and the chat connection for a call while the app is not on screen,
 * and shows that in the notifications. `CallPhone` starts and stops it.
 */
class CallService : Service() {
    private val app get() = application as ZrustApp

    override fun onBind(intent: Intent?) = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == HANG_UP) {
            app.state.calls.hangUp()
            if (app.state.calls.call == null) stopSelf() // from a notification that outlived its process
            return START_NOT_STICKY
        }
        try {
            app.notifier.startCall(this)
            app.state.core.setInCall(true)
        } catch (error: RuntimeException) {
            // Android does not allow it now. The call goes on while the app is on screen.
            Log.w(TAG, "The call cannot go on off screen: ${error.javaClass.simpleName}")
            stopSelf()
        }
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        app.state.core.setInCall(false)
    }
}
