package app.zrust.unofficial

import android.app.Application
import android.os.Bundle
import android.os.Handler
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.isImeVisible
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp

class ZrustApp : Application() {
    val notifier by lazy { Notifier(this) }
    val appearance by lazy { AppearanceState(this) }
    val state by lazy {
        val main = Handler(mainLooper)
        attachFolder(this).deleteRecursively() // left if the process ended while sending
        val updater = Updater(this).apply { clear() } // also left if the process ended
        val core = createCore()
        AppState(core, notifier, updater, lockState(this), AndroidPhone(this, core, notifier), settingsState(this))
            .apply { start(filesDir.path) { main.post(it) } }
    }
}

class MainActivity : ComponentActivity() {
    private val state get() = (application as ZrustApp).state
    private val appearance get() = (application as ZrustApp).appearance

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        setContent { ZrustTheme(appearance) { Locked(state.lock) { App(state) } } }
    }

    override fun onStart() {
        super.onStart()
        state.setVisible(true)
    }

    override fun onStop() {
        super.onStop()
        // Turning the phone also stops the activity, and is not leaving the app.
        if (!isChangingConfigurations) state.setVisible(false)
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun App(state: AppState) {
    Surface(Modifier.fillMaxSize()) {
        when {
            state.startFailed -> Text(
                stringResource(R.string.start_failed),
                Modifier.screenPadding().padding(24.dp),
                color = MaterialTheme.colorScheme.error,
            )
            state.account == null -> SignInScreen(state)
            else -> {
                // Keeps the place in a list while another screen covers it.
                val places = rememberSaveableStateHolder()
                BackHandler(state.screen != Screen.INBOX, state::back)
                val hasTabs = state.hasTabs
                val call = state.calls.call
                if (call != null) CallScreen(state, call) else Column(if (hasTabs) Modifier.imePadding() else Modifier) {
                    // The bar already keeps clear of Android's own.
                    Box(Modifier.weight(1f).then(if (hasTabs) Modifier.consumeWindowInsets(WindowInsets.navigationBars.only(WindowInsetsSides.Bottom)) else Modifier)) {
                        places.SaveableStateProvider(state.screen) {
                            when (state.screen) {
                                Screen.INBOX -> InboxScreen(state)
                                Screen.THREAD -> ChatScreen(state)
                                Screen.MEMBERS -> MembersScreen(state)
                                Screen.ME -> MeScreen(state)
                                Screen.SETTINGS -> SettingsScreen(state)
                                Screen.PROFILE -> ProfileScreen(state)
                                Screen.FRIENDS -> FriendsScreen(state)
                            }
                        }
                    }
                    if (hasTabs && !WindowInsets.isImeVisible) TabBar(state)
                }
                // A conversation starts at its newest message each time it is opened, and a profile or the settings at the top.
                LaunchedEffect(state.screen) {
                    for (screen in listOf(Screen.PROFILE, Screen.SETTINGS)) if (state.screen != screen) places.removeState(screen)
                    if (state.hasTabs) places.removeState(Screen.THREAD)
                }
            }
        }
    }
}
