package app.zrust.unofficial

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

private val AVATAR = 56.dp

/** The user's own tab. The settings are a screen of their own behind the button at the top. */
@Composable
fun MeScreen(state: AppState) {
    val own = state.profile.own
    // Zalo can leave the name out of the sign-in answer, and then the account is only a phone number.
    LaunchedEffect(Unit) { if (own == null) state.core.loadProfile(OWN_PROFILE) }
    val name = own?.name ?: state.account.orEmpty()
    val myCloud = state.inbox.conversations.find { it.isMyCloud }
    Column(Modifier.screenPadding().padding(start = 16.dp, top = 8.dp, end = 16.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Title(stringResource(R.string.tab_me), Modifier.weight(1f))
            IconButton({ state.open(Screen.SETTINGS) }, Modifier.size(48.dp)) {
                Icon(Symbols.settings, stringResource(R.string.settings))
            }
        }
        Column(Modifier.verticalScroll(rememberScrollState())) {
            MeRow(name, stringResource(R.string.my_profile), { state.openProfile(OWN_PROFILE, name) }) {
                Avatar(name, picture = loaded(state.pictures, own?.avatar.orEmpty()), size = AVATAR)
            }
            if (myCloud != null) {
                HorizontalDivider(Modifier.padding(start = AVATAR + 12.dp)) // from where the names start
                MeRow(myCloud.title, stringResource(R.string.my_cloud_note), { state.openThread(myCloud) }) {
                    ConversationAvatar(state, myCloud, AVATAR)
                }
            }
        }
    }
}

@Composable
private fun MeRow(title: String, note: String, onClick: () -> Unit, picture: @Composable () -> Unit) {
    Row(
        Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(12.dp))
            .clickable(role = Role.Button, onClick = onClick)
            .clearAndSetSemantics { contentDescription = "$title, $note" }
            .padding(vertical = 12.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        picture()
        Column {
            Text(title, fontSize = 17.sp, fontWeight = FontWeight.SemiBold)
            Text(note, color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 14.sp)
        }
    }
}
