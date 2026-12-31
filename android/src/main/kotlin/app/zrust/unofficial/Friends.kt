package app.zrust.unofficial

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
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
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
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
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/** The user's friends. Call `load` only when the user asks for them: it is a request to Zalo. */
class FriendsState(private val core: Core) {
    /** Null until Zalo has sent it once. A load that fails keeps it. */
    var list by mutableStateOf<List<Friend>?>(null)
        private set
    var error by mutableStateOf<String?>(null)
        private set
    var loading by mutableStateOf(false)
        private set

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
    var search by rememberSaveable { mutableStateOf("") }
    val list = rememberLazyListState()
    val shown = remember(all, search) { all.filter { titleMatches(it.name, search) } }
    Column(
        Modifier.screenPadding().padding(start = 16.dp, top = 16.dp, end = 16.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        TitleBar(stringResource(R.string.new_chat), state::back)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(
                when {
                    friends.loading -> stringResource(R.string.loading_friends)
                    error != null -> error
                    all.isEmpty() -> stringResource(R.string.no_friends)
                    shown.isEmpty() -> stringResource(R.string.no_friend_match)
                    else -> pluralStringResource(R.plurals.friend_count, shown.size, shown.size)
                },
                Modifier.weight(1f).semantics { liveRegion = LiveRegionMode.Polite },
                color = MaterialTheme.colorScheme.run { if (error != null) this.error else onSurfaceVariant },
            )
            OutlinedButton(friends::load, enabled = !friends.loading) {
                Text(stringResource(if (error != null) R.string.load_again else R.string.refresh))
            }
        }
        if (all.isNotEmpty()) {
            OutlinedTextField(
                value = search,
                onValueChange = {
                    search = it
                    list.requestScrollToItem(0)
                },
                modifier = Modifier.fillMaxWidth(),
                label = { Text(stringResource(R.string.search_friends)) },
                singleLine = true,
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
            )
        }
        LazyColumn(
            state = list,
            contentPadding = WindowInsets.safeDrawing.only(WindowInsetsSides.Bottom).asPaddingValues(),
        ) {
            items(shown, key = { it.id }) { friend ->
                FriendRow(friend, state.pictures) { state.openFriend(friend) }
            }
        }
    }
}

/** TalkBack reads a row as one button with the friend's name. */
@Composable
private fun FriendRow(friend: Friend, pictures: PictureState, onClick: () -> Unit) {
    Column(
        Modifier
            .clickable(onClickLabel = stringResource(R.string.open_chat), role = Role.Button, onClick = onClick)
            .clearAndSetSemantics { contentDescription = friend.name },
    ) {
        Row(
            Modifier.fillMaxWidth().heightIn(min = 56.dp).padding(horizontal = 4.dp, vertical = 8.dp),
            horizontalArrangement = Arrangement.spacedBy(12.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            // Not for the rows that only pass by.
            Avatar(friend.name, picture = loaded(pictures, friend.avatar, afterMs = 300))
            Text(friend.name, Modifier.weight(1f), fontSize = 17.sp)
        }
        HorizontalDivider()
    }
}
