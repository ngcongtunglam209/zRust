package app.zrust.unofficial

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/** The user's friends. The core loads them once a day, so call `load` only when the user asks: it is a request to Zalo. */
class FriendsState(private val core: Core) {
    /** Null until Zalo has sent it once. A load that fails keeps it. */
    var list by mutableStateOf<List<Friend>?>(null)
        private set
    private val avatars by derivedStateOf { list.orEmpty().associate { it.id to it.avatar } }
    var error by mutableStateOf<String?>(null)
        private set
    var loading by mutableStateOf(false)
        private set

    /** Empty if the person has none, is no friend, or the list is not held. */
    fun avatar(id: Long) = avatars[id].orEmpty()

    fun load() {
        if (loading) return
        loading = true
        error = null
        core.loadFriends()
    }

    fun onEvent(event: Event) {
        when (event) {
            is Event.Friends -> {
                loading = false
                error = event.error
                if (event.error == null) list = event.friends
            }
            Event.SignedOut -> {
                loading = false
                error = null
                list = null
            }
            else -> {}
        }
    }
}

@Composable
fun FriendsScreen(state: AppState) {
    val friends = state.friends
    val all = friends.list.orEmpty()
    val error = friends.error
    val tg = LocalTelegram.current
    var search by rememberSaveable { mutableStateOf("") }
    val list = rememberLazyListState()
    val shown = remember(all, search) { all.filter { titleMatches(it.name, search) } }
    Column {
        // Telegram iOS Contacts header
        Column(
            Modifier
                .fillMaxWidth()
                .background(tg.headerBg)
                .screenPadding()
                .padding(horizontal = 12.dp, vertical = 8.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Box(Modifier.fillMaxWidth()) {
                Text(
                    stringResource(R.string.tab_contacts),
                    Modifier.align(Alignment.Center),
                    color = tg.headerFg,
                    fontSize = 18.sp,
                    fontWeight = FontWeight.SemiBold,
                )
                TextButton(
                    friends::load,
                    Modifier.align(Alignment.CenterEnd),
                    enabled = !friends.loading,
                ) {
                    Text(
                        stringResource(if (error != null) R.string.load_again else R.string.refresh),
                        color = tg.headerAccent,
                        fontSize = 15.sp,
                        fontWeight = FontWeight.Medium,
                    )
                }
            }
            if (all.isNotEmpty()) {
                SearchField(search, stringResource(R.string.search_friends)) {
                    search = it
                    list.requestScrollToItem(0)
                }
            }
        }
        HorizontalDivider(thickness = 0.5.dp, color = tg.divider)
        Text(
            when {
                friends.loading -> stringResource(R.string.loading_friends)
                error != null -> error
                all.isEmpty() -> stringResource(R.string.no_friends)
                shown.isEmpty() -> stringResource(R.string.no_friend_match)
                else -> pluralStringResource(R.plurals.friend_count, shown.size, shown.size).uppercase()
            },
            Modifier
                .fillMaxWidth()
                .padding(horizontal = 16.dp, vertical = 8.dp)
                .semantics { liveRegion = LiveRegionMode.Polite },
            fontSize = 12.sp,
            fontWeight = FontWeight.SemiBold,
            color = MaterialTheme.colorScheme.run { if (error != null) this.error else onSurfaceVariant },
        )
        LazyColumn(state = list) {
            items(shown, key = { it.id }) { friend ->
                FriendRow(friend, state.pictures) { state.openFriend(friend) }
            }
        }
    }
}

/** TalkBack reads a row as one button with the friend's name. */
@Composable
private fun FriendRow(friend: Friend, pictures: PictureState, onClick: () -> Unit) {
    val tg = LocalTelegram.current
    Column(
        Modifier
            .clickable(onClickLabel = stringResource(R.string.open_chat), role = Role.Button, onClick = onClick)
            .clearAndSetSemantics { contentDescription = friend.name },
    ) {
        Row(
            Modifier.fillMaxWidth().heightIn(min = 58.dp).padding(horizontal = 14.dp, vertical = 7.dp),
            horizontalArrangement = Arrangement.spacedBy(12.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            // Not for the rows that only pass by.
            Avatar(friend.name, picture = loaded(pictures, friend.avatar, afterMs = 300), size = 44.dp)
            Text(friend.name, Modifier.weight(1f), fontSize = 16.sp, fontWeight = FontWeight.Medium)
        }
        HorizontalDivider(Modifier.padding(start = 70.dp), thickness = 0.5.dp, color = tg.divider)
    }
}
