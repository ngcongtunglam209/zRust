package app.zrust.unofficial

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/** The user's own tab, styled after Telegram iOS Settings/Profile hub. */
@Composable
fun MeScreen(state: AppState) {
    val own = state.profile.own
    LaunchedEffect(Unit) { if (own == null) state.core.loadProfile(OWN_PROFILE) }
    val name = own?.name ?: state.account.orEmpty()
    val myCloud = state.inbox.conversations.find { it.isMyCloud }
    val tg = LocalTelegram.current
    val colors = MaterialTheme.colorScheme

    Column(Modifier.fillMaxSize().background(colors.surfaceContainer)) {
        // Telegram iOS navigation bar
        Column(Modifier.fillMaxWidth().background(tg.headerBg)) {
            Box(Modifier.fillMaxWidth().screenPadding().padding(horizontal = 8.dp, vertical = 6.dp)) {
                Text(
                    stringResource(R.string.tab_me),
                    Modifier.align(Alignment.Center),
                    color = tg.headerFg,
                    fontSize = 18.sp,
                    fontWeight = FontWeight.SemiBold,
                )
                TextButton({ state.open(Screen.SETTINGS) }, Modifier.align(Alignment.CenterEnd)) {
                    Text(
                        stringResource(R.string.settings),
                        color = tg.headerAccent,
                        fontSize = 15.sp,
                        fontWeight = FontWeight.Medium,
                    )
                }
            }
            HorizontalDivider(thickness = 0.5.dp, color = tg.divider)
        }

        Column(
            Modifier
                .fillMaxWidth()
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 16.dp, vertical = 18.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(16.dp),
        ) {
            // Centered iOS Telegram Profile Hero
            Column(
                Modifier
                    .clip(RoundedCornerShape(16.dp))
                    .clickable(role = Role.Button) { state.openProfile(OWN_PROFILE, name) }
                    .padding(horizontal = 16.dp, vertical = 8.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Avatar(name, picture = loaded(state.pictures, own?.avatar.orEmpty()), size = 88.dp)
                Text(name, fontSize = 22.sp, fontWeight = FontWeight.Bold, textAlign = TextAlign.Center)
                if (!own?.username.isNullOrEmpty()) {
                    Text("@${own?.username}", color = colors.onSurfaceVariant, fontSize = 14.sp)
                }
            }

            // Grouped iOS Inset Card
            Surface(Modifier.fillMaxWidth(), shape = RoundedCornerShape(14.dp), color = colors.surface) {
                Column {
                    MeCardRow(
                        title = stringResource(R.string.my_profile),
                        note = name,
                        iconBg = Color(0xFF007AFF),
                        onClick = { state.openProfile(OWN_PROFILE, name) },
                    ) {
                        Icon(Symbols.person, contentDescription = null, Modifier.size(18.dp), tint = Color.White)
                    }
                    if (myCloud != null) {
                        HorizontalDivider(Modifier.padding(start = 58.dp), thickness = 0.5.dp, color = tg.divider)
                        MeCardRow(
                            title = myCloud.title,
                            note = stringResource(R.string.my_cloud_note),
                            iconBg = Color(0xFF5AC8FA),
                            onClick = { state.openThread(myCloud) },
                        ) {
                            Icon(Symbols.myCloud, contentDescription = null, Modifier.size(18.dp), tint = Color.White)
                        }
                    }
                    HorizontalDivider(Modifier.padding(start = 58.dp), thickness = 0.5.dp, color = tg.divider)
                    MeCardRow(
                        title = stringResource(R.string.settings),
                        note = stringResource(R.string.app_name),
                        iconBg = Color(0xFF8E8E93),
                        onClick = { state.open(Screen.SETTINGS) },
                    ) {
                        Icon(Symbols.settings, contentDescription = null, Modifier.size(18.dp), tint = Color.White)
                    }
                }
            }
        }
    }
}

@Composable
private fun MeCardRow(
    title: String,
    note: String,
    iconBg: Color,
    onClick: () -> Unit,
    icon: @Composable () -> Unit,
) {
    Row(
        Modifier
            .fillMaxWidth()
            .clickable(role = Role.Button, onClick = onClick)
            .clearAndSetSemantics { contentDescription = "$title, $note" }
            .padding(horizontal = 14.dp, vertical = 12.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(
            Modifier.size(32.dp).clip(RoundedCornerShape(8.dp)).background(iconBg),
            contentAlignment = Alignment.Center,
        ) { icon() }
        Column(Modifier.weight(1f)) {
            Text(title, fontSize = 16.sp, fontWeight = FontWeight.Medium)
            if (note.isNotEmpty()) {
                Text(note, color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 13.sp)
            }
        }
        Icon(Symbols.forward, contentDescription = null, Modifier.size(18.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}
