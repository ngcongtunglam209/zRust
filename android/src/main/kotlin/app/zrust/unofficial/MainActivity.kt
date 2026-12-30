package app.zrust.unofficial

import android.app.Application
import android.os.Bundle
import android.os.Handler
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp

class ZrustApp : Application() {
    val state by lazy {
        val main = Handler(mainLooper)
        AppState(createCore()).apply { start(filesDir.path) { main.post(it) } }
    }
}

class MainActivity : ComponentActivity() {
    private val state get() = (application as ZrustApp).state

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        setContent { ZrustTheme { App(state) } }
    }

    override fun onStart() {
        super.onStart()
        state.core.setVisible(true)
    }

    override fun onStop() {
        super.onStop()
        // Turning the phone also stops the activity, and must not close the chat connection.
        if (!isChangingConfigurations) state.core.setVisible(false)
    }
}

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
                places.SaveableStateProvider(state.screen) {
                    when (state.screen) {
                        Screen.INBOX -> InboxScreen(state)
                        Screen.THREAD -> NotYet(state)
                        Screen.MEMBERS -> MembersScreen(state)
                        Screen.ACCOUNT -> AccountScreen(state)
                    }
                }
            }
        }
    }
}

/** In place of the screens that are not written yet. */
@Composable
private fun NotYet(state: AppState) {
    Column(Modifier.screenPadding().padding(16.dp)) {
        TitleBar(state.thread?.title.orEmpty(), state::back)
        Text(stringResource(R.string.not_yet))
    }
}
