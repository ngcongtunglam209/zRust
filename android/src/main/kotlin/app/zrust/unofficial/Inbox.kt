package app.zrust.unofficial

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.time.ZonedDateTime

private val AVATAR = 58.dp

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

/** Of the chats that are not groups, only My Cloud loads older messages. */
val Conversation.isMyCloud get() = !isGroup && loadsOlder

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

private enum class InboxFilter(val label: String) {
    ALL("Tất cả"),
    UNREAD("Chưa đọc"),
    GROUPS("Nhóm"),
    PERSONAL("Cá nhân"),
}

@Composable
fun InboxScreen(state: AppState) {
    val inbox = state.inbox
    val tg = LocalTelegram.current
    val appearance = LocalAppearance.current
    var search by rememberSaveable { mutableStateOf("") }
    var filter by rememberSaveable { mutableStateOf(InboxFilter.ALL) }
    val list = rememberLazyListState()
    val now = remember(inbox.conversations) { ZonedDateTime.now() }

    Column {
        // Telegram iOS navigation bar: frosted light/dark surface with centered bold title & compact search bar
        Column(
            Modifier
                .fillMaxWidth()
                .background(tg.headerBg)
                .screenPadding()
                .padding(horizontal = 12.dp, vertical = 10.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
                Text(
                    stringResource(R.string.messages),
                    color = tg.headerFg,
                    fontSize = 18.sp,
                    fontWeight = FontWeight.SemiBold,
                )
            }
            SearchField(search, stringResource(R.string.search)) {
                search = it
                list.requestScrollToItem(0)
            }
            // Telegram iOS Chat Folder tabs
            Row(
                Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                for (tab in InboxFilter.entries) {
                    val selected = filter == tab
                    Surface(
                        Modifier.clickable {
                            filter = tab
                            list.requestScrollToItem(0)
                        },
                        shape = RoundedCornerShape(16.dp),
                        color = if (selected) tg.headerAccent else tg.searchBg,
                    ) {
                        Text(
                            tab.label,
                            Modifier.padding(horizontal = 12.dp, vertical = 5.dp),
                            color = if (selected) androidx.compose.ui.graphics.Color.White else MaterialTheme.colorScheme.onSurfaceVariant,
                            fontSize = 13.sp,
                            fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Medium,
                        )
                    }
                }
            }
        }
        HorizontalDivider(thickness = 0.5.dp, color = tg.divider)
        val canRefresh = inbox.liveDown || inbox.loadFailed
        if (state.status.isNotEmpty() || canRefresh) {
            Row(
                Modifier.padding(horizontal = 12.dp, vertical = 6.dp),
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
        if (state.busy && inbox.conversations.isEmpty()) {
            LoadingRows()
            return@Column
        }
        val pinned = appearance.pinnedKeys
        val shown = remember(inbox.conversations, search, filter, pinned) {
            inbox.conversations
                .filter { titleMatches(it.title, search) }
                .filter {
                    when (filter) {
                        InboxFilter.ALL -> true
                        InboxFilter.UNREAD -> it.unread
                        InboxFilter.GROUPS -> it.isGroup
                        InboxFilter.PERSONAL -> !it.isGroup
                    }
                }
                .sortedByDescending { "${it.isGroup}_${it.id}" in pinned }
        }
        if (shown.isEmpty() && inbox.conversations.isNotEmpty()) {
            Text(stringResource(R.string.no_match), Modifier.padding(horizontal = 16.dp, vertical = 12.dp))
        }
        LazyColumn(state = list, contentPadding = PaddingValues(top = 4.dp)) {
            items(shown, key = { "${it.isGroup} ${it.id}" }) {
                val pinKey = "${it.isGroup}_${it.id}"
                ConversationRow(it, pinKey in pinned, now, state) { appearance.togglePin(pinKey) }
            }
        }
    }
}

@Composable
fun ConversationAvatar(state: AppState, item: Conversation, size: Dp) {
    // A chat just begun from the friends list has no picture of its own yet.
    val url = item.avatar.ifEmpty { if (item.isGroup) "" else state.friends.avatar(item.id) }
    val symbol = when {
        item.isGroup -> Symbols.group
        item.isMyCloud -> Symbols.myCloud
        else -> null
    }
    // Not for the rows that only pass by.
    Avatar(item.title, symbol, loaded(state.pictures, url, afterMs = 300), size)
}

/** TalkBack reads a row as one button: title, muted, unread, last message, time. */
@Composable
private fun ConversationRow(
    item: Conversation,
    pinned: Boolean,
    now: ZonedDateTime,
    state: AppState,
    onTogglePin: () -> Unit,
) {
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    val tg = LocalTelegram.current
    var menu by remember { mutableStateOf(false) }
    val time = timeLabel(item.lastTsMs, now, stringResource(R.string.yesterday))
    val spoken = listOfNotNull(
        item.title,
        if (item.muted) stringResource(R.string.muted) else null,
        if (item.unread) stringResource(R.string.unread) else null,
        item.preview,
        time,
    ).joinToString()
    Box {
        Column(
            Modifier
                .combinedClickable(
                    role = Role.Button,
                    onClick = { state.openThread(item) },
                    onLongClick = { menu = true },
                )
                .clearAndSetSemantics { contentDescription = spoken },
        ) {
            Row(
                Modifier.fillMaxWidth().heightIn(min = 72.dp).padding(horizontal = 12.dp, vertical = 9.dp),
                horizontalArrangement = Arrangement.spacedBy(12.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                ConversationAvatar(state, item, AVATAR)
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
                    Row(
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text(
                            item.title,
                            Modifier.weight(1f),
                            fontSize = 16.sp,
                            fontWeight = FontWeight.SemiBold,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        if (item.muted) Icon(Symbols.muted, contentDescription = null, Modifier.size(15.dp), tint = quiet)
                        Text(time, color = quiet, fontSize = 13.sp)
                    }
                    Row(
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text(
                            item.preview,
                            Modifier.weight(1f),
                            color = quiet,
                            fontSize = 15.sp,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        if (pinned) {
                            Text("📌", fontSize = 12.sp)
                        }
                        if (item.unread) {
                            Box(
                                Modifier
                                    .size(11.dp)
                                    .background(if (item.muted) tg.unreadBadgeMuted else tg.unreadBadge, CircleShape),
                            )
                        }
                    }
                }
            }
            HorizontalDivider(
                Modifier.padding(start = 12.dp + AVATAR + 12.dp),
                thickness = 0.5.dp,
                color = MaterialTheme.colorScheme.outlineVariant,
            )
        }
        DropdownMenu(menu, { menu = false }) {
            DropdownMenuItem(
                text = { Text(if (pinned) "Bỏ ghim cuộc trò chuyện" else "Ghim lên đầu") },
                onClick = {
                    menu = false
                    onTogglePin()
                },
            )
            DropdownMenuItem(
                text = { Text(if (item.unread) "Đánh dấu đã đọc" else "Đánh dấu chưa đọc") },
                onClick = {
                    menu = false
                    if (item.unread) state.markOpened(item.id)
                    else state.inbox.change(item.id) { it.copy(unread = true) }
                },
            )
        }
    }
}

/** Grey rows while the first load runs, so the page is not blank. */
@Composable
private fun LoadingRows() {
    val loading = stringResource(R.string.loading)
    Column(Modifier.clearAndSetSemantics { contentDescription = loading }) {
        repeat(6) {
            Row(
                Modifier.heightIn(min = 68.dp).padding(start = 4.dp),
                horizontalArrangement = Arrangement.spacedBy(12.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                GreyBar(AVATAR, AVATAR)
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
