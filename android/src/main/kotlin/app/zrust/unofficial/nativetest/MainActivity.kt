package app.zrust.unofficial.nativetest

import android.os.Bundle
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import java.time.ZonedDateTime
import kotlinx.coroutines.delay

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        setContent {
            var loaded by rememberSaveable { mutableStateOf(false) }
            LaunchedEffect(Unit) {
                delay(1000) // long enough to see the grey rows
                loaded = true
            }
            val now = remember { ZonedDateTime.now() }
            val conversations = remember { madeUpConversations(now) }
            InboxTheme {
                Inbox(
                    conversations = if (loaded) conversations else null,
                    now = now,
                    onOpen = { Toast.makeText(this, R.string.list_only, Toast.LENGTH_SHORT).show() },
                )
            }
        }
    }
}
