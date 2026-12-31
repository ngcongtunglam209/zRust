package app.zrust.unofficial

import android.app.Activity.RESULT_OK
import android.app.KeyguardManager
import android.content.Context
import android.content.Intent
import android.hardware.biometrics.BiometricManager.Authenticators
import android.hardware.biometrics.BiometricPrompt
import android.os.Build
import android.os.CancellationSignal
import android.os.SystemClock
import android.view.WindowManager.LayoutParams.FLAG_SECURE
import androidx.activity.compose.LocalActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.StartActivityForResult
import androidx.annotation.RequiresApi
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.core.content.edit

/** Long enough to answer a call or pick a photo. The strings name it too. */
const val LOCK_AFTER_MS = 30_000L

/** Whether the user has to pass the phone's own check before zrust shows anything. `now` must count sleep. */
class LockState(
    on: Boolean = false,
    private val save: (Boolean) -> Unit = {},
    private val now: () -> Long = SystemClock::elapsedRealtime,
) {
    var on by mutableStateOf(on)
        private set
    var locked by mutableStateOf(on)
        private set

    /** The phone's check has to be shown now. */
    var due by mutableStateOf(on)
        private set

    /** The phone had no screen lock when the check was due. */
    var impossible by mutableStateOf(false)
        private set
    private var asking = false
    private var change: Boolean? = null
    private var leftAt: Long? = null

    fun left() {
        if (on) leftAt = now()
    }

    fun returned() {
        val left = leftAt ?: return
        leftAt = null
        if (now() - left >= LOCK_AFTER_MS) locked = true
        // Coming back from the check itself must not start it again.
        if (locked && !asking) due = true
    }

    /** With `change` to turn the lock on or off once the check is passed. */
    fun ask(change: Boolean? = null) {
        this.change = change
        due = true
    }

    fun asked(possible: Boolean) {
        due = false
        asking = possible
        impossible = !possible
        if (!possible) change = null
    }

    fun answered(passed: Boolean) {
        val wanted = change
        asking = false
        change = null
        if (!passed) return
        locked = false
        if (wanted != null) {
            on = wanted
            save(wanted)
        }
    }
}

fun lockState(context: Context): LockState {
    val settings = context.getSharedPreferences("lock", Context.MODE_PRIVATE)
    return LockState(settings.getBoolean("on", false), { settings.edit { putBoolean("on", it) } })
}

/** Draws `content` only while it is unlocked, and shows the phone's check when it is due. */
@Composable
fun Locked(lock: LockState, content: @Composable () -> Unit) {
    val context = LocalContext.current
    val window = LocalActivity.current?.window
    val secure = if (lock.on) FLAG_SECURE else 0
    SideEffect { window?.setFlags(secure, FLAG_SECURE) }

    val title = stringResource(R.string.lock_check)
    val screenLock = rememberLauncherForActivityResult(StartActivityForResult()) { lock.answered(it.resultCode == RESULT_OK) }
    LaunchedEffect(lock.due) {
        if (!lock.due) return@LaunchedEffect
        val keyguard = context.getSystemService(KeyguardManager::class.java)
        val question = screenLockQuestion(keyguard, title)
        lock.asked(possible = question != null)
        when {
            question == null -> {}
            Build.VERSION.SDK_INT >= 30 -> showCheck(context, title, lock::answered)
            else -> screenLock.launch(question)
        }
    }

    // Keeps the place in a list, and the answer of a picker that was open when it locked.
    val places = rememberSaveableStateHolder()
    if (lock.locked) LockScreen(lock) else places.SaveableStateProvider("app", content)
}

/** Android's own screen that asks for the PIN, pattern, password or fingerprint. Null without a screen lock. */
@Suppress("DEPRECATION") // its replacement accepts the PIN only from Android 10, and reliably from 11
private fun screenLockQuestion(keyguard: KeyguardManager, title: String): Intent? =
    if (keyguard.isDeviceSecure) keyguard.createConfirmDeviceCredentialIntent(title, null) else null

/** Android falls back to the PIN, pattern or password by itself if there is no fingerprint or face to check. */
@RequiresApi(30)
private fun showCheck(context: Context, title: String, onAnswer: (Boolean) -> Unit) {
    val answer = object : BiometricPrompt.AuthenticationCallback() {
        override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) = onAnswer(true)
        override fun onAuthenticationError(code: Int, message: CharSequence) = onAnswer(false)
    }
    BiometricPrompt.Builder(context)
        .setTitle(title)
        .setAllowedAuthenticators(Authenticators.BIOMETRIC_WEAK or Authenticators.DEVICE_CREDENTIAL)
        .build()
        .authenticate(CancellationSignal(), context.mainExecutor, answer)
}

@Composable
private fun LockScreen(lock: LockState) {
    Surface(Modifier.fillMaxSize()) {
        Column(
            Modifier.screenPadding().verticalScroll(rememberScrollState()).padding(24.dp),
            verticalArrangement = Arrangement.spacedBy(16.dp),
        ) {
            Title(stringResource(R.string.locked))
            NoScreenLock(lock)
            WideButton(stringResource(R.string.unlock), { lock.ask() }, primary = true)
        }
    }
}

@Composable
private fun NoScreenLock(lock: LockState) {
    if (!lock.impossible) return
    Text(
        stringResource(R.string.no_screen_lock),
        Modifier.semantics { liveRegion = LiveRegionMode.Polite },
        color = MaterialTheme.colorScheme.error,
    )
}

/** The part of the settings about the lock. */
@Composable
fun LockSettings(lock: LockState) {
    Setting(stringResource(R.string.lock_on), stringResource(R.string.lock_note), lock.on, lock::ask)
    NoScreenLock(lock)
}
