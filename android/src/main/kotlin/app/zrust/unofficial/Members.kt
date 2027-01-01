package app.zrust.unofficial

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/** The group asked about last. While both are null, its members are still loading. */
class MembersState {
    var list by mutableStateOf<Event.Members?>(null)
        private set
    var error by mutableStateOf<String?>(null)
        private set

    /** Call it when `loadMembers` was accepted, so the group before does not show meanwhile. */
    fun loading() {
        list = null
        error = null
    }

    fun onEvent(event: Event) {
        when (event) {
            is Event.Members -> list = event
            is Event.MembersFailed -> error = event.error
            Event.SignedOut -> loading()
            else -> {}
        }
    }
}

@Composable
fun MembersScreen(state: AppState) {
    val list = state.members.list
    val error = state.members.error
    val tg = LocalTelegram.current
    Column {
        Column(Modifier.fillMaxWidth().background(tg.headerBg)) {
            Box(Modifier.fillMaxWidth().screenPadding().padding(horizontal = 4.dp, vertical = 4.dp)) {
                CompositionLocalProvider(LocalContentColor provides tg.headerAccent) {
                    BackButton(state::back)
                }
                Text(
                    stringResource(R.string.members),
                    Modifier.align(Alignment.Center).semantics { heading() },
                    color = tg.headerFg,
                    fontSize = 18.sp,
                    fontWeight = FontWeight.SemiBold,
                )
            }
            HorizontalDivider(thickness = 0.5.dp, color = tg.divider)
        }
        Text(
            when {
                error != null -> error
                list == null -> stringResource(R.string.loading_members)
                list.hidden -> stringResource(R.string.members_hidden, list.total)
                list.received < list.total -> stringResource(R.string.members_part, list.received, list.total)
                else -> pluralStringResource(R.plurals.member_count, list.total, list.total).uppercase()
            },
            Modifier
                .fillMaxWidth()
                .padding(horizontal = 16.dp, vertical = 8.dp)
                .semantics { liveRegion = LiveRegionMode.Polite },
            fontSize = 12.sp,
            fontWeight = FontWeight.SemiBold,
            color = MaterialTheme.colorScheme.run { if (error != null) this.error else onSurfaceVariant },
        )
        LazyColumn(
            contentPadding = WindowInsets.safeDrawing.only(WindowInsetsSides.Bottom).asPaddingValues(),
        ) {
            items(list?.members.orEmpty(), key = { it.id }) { member ->
                MemberRow(member, state.pictures) { state.openProfile(member.id, member.name) }
            }
        }
    }
}

@Composable
private fun MemberRow(member: Member, pictures: PictureState, onClick: () -> Unit) {
    val tg = LocalTelegram.current
    // The row reads as one, because it can be clicked.
    Column(Modifier.clickable(onClickLabel = stringResource(R.string.see_profile), role = Role.Button, onClick = onClick)) {
        Row(
            Modifier.fillMaxWidth().heightIn(min = 58.dp).padding(horizontal = 14.dp, vertical = 7.dp),
            horizontalArrangement = Arrangement.spacedBy(12.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Avatar(member.name, picture = loaded(pictures, member.avatar, afterMs = 300), size = 44.dp)
            val role = when (member.role) {
                "Owner" -> stringResource(R.string.owner)
                "Admin" -> stringResource(R.string.admin)
                else -> member.role
            }
            Column(Modifier.weight(1f)) {
                Text(member.name, fontSize = 16.sp, fontWeight = FontWeight.Medium)
                if (role.isNotEmpty()) {
                    Text(role, color = MaterialTheme.colorScheme.primary, fontSize = 13.sp, fontWeight = FontWeight.SemiBold)
                }
            }
        }
        HorizontalDivider(Modifier.padding(start = 70.dp), thickness = 0.5.dp, color = tg.divider)
    }
}
