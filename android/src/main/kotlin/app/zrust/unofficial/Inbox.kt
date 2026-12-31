package app.zrust.unofficial

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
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
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.time.ZonedDateTime

class InboxState {
    /** Newest first. */
    var conversations by mutableStateOf<List<Conversation>>(emptyList())
        private set

    /** New messages do not arrive by themselves. */
    var liveDown by mutableStateOf(false)
        private set
    var loadFailed by mutableStateOf(false)
        private set

    fun onEvent(event: Event) {
        when (event) {
            is Event.Inbox -> conversations = event.conversations
            is Event.LoadFailed -> loadFailed = event.on
            is Event.LiveDown -> liveDown = event.on
            Event.Connected -> liveDown = false
            is Event.Sending, is Event.SendDone -> conversations = conversations.map { it.after(event) }
            is Event.Older -> if (event.error == null) {
                change(event.threadId) { it.copy(messages = event.messages) }
            }
            is Event.SignedIn, Event.SignedOut -> {
                conversations = emptyList()
                loadFailed = false
            }
            else -> {}
        }
    }

    fun change(id: Long, change: (Conversation) -> Conversation) {
        conversations = conversations.map { if (it.id == id) change(it) else it }
    }
}

/** Adds the message being sent. Later it gets its time, or goes away. The load that follows replaces it. */
fun Conversation.after(event: Event): Conversation = when {
    event is Event.Sending && event.threadId == id -> copy(messages = messages + event.message)
    event is Event.SendDone && event.threadId == id -> copy(messages = sent(messages, event.error == null))
    else -> this
}

private fun sent(messages: List<Message>, confirmed: Boolean): List<Message> {
    if (!confirmed) return messages.filterNot { it.sending }
    val now = System.currentTimeMillis()
    return messages.map { if (it.sending) it.copy(sending = false, tsMs = now) else it }
}

@Composable
fun InboxScreen(state: AppState) {
    val inbox = state.inbox
    var search by rememberSaveable { mutableStateOf("") }
    val list = rememberLazyListState()
    val now = remember(inbox.conversations) { ZonedDateTime.now() }

    Column(
        Modifier.screenPadding().padding(start = 16.dp, top = 16.dp, end = 16.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                stringResource(R.string.messages),
                Modifier.weight(1f).semantics { heading() },
                fontSize = 32.sp,
                lineHeight = 40.sp,
                fontWeight = FontWeight.Bold,
            )
            IconButton(state::openFriends, Modifier.size(48.dp)) {
                Icon(Symbols.newChat, stringResource(R.string.new_chat))
            }
            IconButton({ state.open(Screen.SETTINGS) }, Modifier.size(48.dp)) {
                Icon(Symbols.settings, stringResource(R.string.settings))
            }
        }
        val canRefresh = inbox.liveDown || inbox.loadFailed
        if (state.status.isNotEmpty() || canRefresh) {
            Row(
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                StatusText(state, Modifier.weight(1f))
                if (canRefresh) {
                    OutlinedButton(state.core::loadMessages, enabled = !state.busy) {
                        Text(stringResource(if (state.busy) R.string.refreshing else R.string.refresh))
                    }
                }
            }
        }
        SendFailureText(state)
        OutlinedTextField(
            value = search,
            onValueChange = {
                search = it
                list.requestScrollToItem(0)
            },
            modifier = Modifier.fillMaxWidth(),
            label = { Text(stringResource(R.string.search)) },
            singleLine = true,
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
        )
        if (state.busy && inbox.conversations.isEmpty()) {
            LoadingRows()
            return@Column
        }
        val shown = remember(inbox.conversations, search) {
            inbox.conversations.filter { titleMatches(it.title, search) }
        }
        if (shown.isEmpty() && inbox.conversations.isNotEmpty()) {
            Text(stringResource(R.string.no_match))
        }
        // Messages come without the picture of a person, so it shows only once the friends list is held.
        val friends = state.friends.list
        val faces = remember(friends) { friends.orEmpty().associate { it.id to it.avatar } }
        LazyColumn(
            state = list,
            // Rows pass behind the navigation bar, and the last one stops above it or the keyboard.
            contentPadding = WindowInsets.safeDrawing.only(WindowInsetsSides.Bottom).asPaddingValues(),
        ) {
            items(shown, key = { "${it.isGroup} ${it.id}" }) {
                val avatar = if (it.isGroup) it.avatar else faces[it.id].orEmpty()
                // Not for the rows that only pass by.
                ConversationRow(it, now, loaded(state.pictures, avatar, afterMs = 300)) { state.openThread(it) }
            }
        }
    }
}

/** TalkBack reads a row as one button: title, muted, unread, last message, time. */
@Composable
private fun ConversationRow(item: Conversation, now: ZonedDateTime, picture: ImageBitmap?, onClick: () -> Unit) {
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    val time = timeLabel(item.lastTsMs, now, stringResource(R.string.yesterday))
    val spoken = listOfNotNull(
        item.title,
        if (item.muted) stringResource(R.string.muted) else null,
        if (item.unread) stringResource(R.string.unread) else null,
        item.preview,
        time,
    ).joinToString()
    Column(
        Modifier
            .clickable(role = Role.Button, onClick = onClick)
            .clearAndSetSemantics { contentDescription = spoken },
    ) {
        Row(
            Modifier.fillMaxWidth().heightIn(min = 65.dp).padding(horizontal = 4.dp, vertical = 8.dp),
            horizontalArrangement = Arrangement.spacedBy(12.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Avatar(
                item.title,
                when {
                    item.isGroup -> Symbols.group
                    item.loadsOlder -> Symbols.myCloud // of the chats that are not groups, only My Cloud does
                    else -> null
                },
                picture,
            )
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Row(
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        item.title,
                        Modifier.weight(1f),
                        fontSize = 17.sp,
                        fontWeight = if (item.unread) FontWeight.Bold else FontWeight.Normal,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                    if (item.muted) Icon(Symbols.muted, contentDescription = null, Modifier.size(16.dp), tint = quiet)
                    if (item.unread) {
                        Box(Modifier.size(8.dp).background(MaterialTheme.colorScheme.primary, CircleShape))
                    }
                    Text(time, color = quiet, fontSize = 14.sp)
                }
                Text(item.preview, color = quiet, fontSize = 15.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
        HorizontalDivider()
    }
}

/** Grey rows while the first load runs, so the page is not blank. */
@Composable
private fun LoadingRows() {
    val loading = stringResource(R.string.loading)
    Column(Modifier.clearAndSetSemantics { contentDescription = loading }) {
        repeat(6) {
            Row(
                Modifier.heightIn(min = 66.dp).padding(start = 4.dp),
                horizontalArrangement = Arrangement.spacedBy(12.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                GreyBar(40.dp, 40.dp)
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    GreyBar(140.dp, 12.dp)
                    GreyBar(200.dp, 10.dp)
                }
            }
        }
    }
}

@Composable
private fun GreyBar(width: Dp, height: Dp) {
    Spacer(Modifier.size(width, height).background(MaterialTheme.colorScheme.outlineVariant, CircleShape))
}
