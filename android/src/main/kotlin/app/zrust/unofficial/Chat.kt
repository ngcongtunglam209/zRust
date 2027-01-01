package app.zrust.unofficial

import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ClipboardManager
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.provider.MediaStore
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.detectTransformGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.layout.wrapContentWidth
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.FilledIconButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.IconButtonDefaults
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TextField
import androidx.compose.material3.TextFieldDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.time.ZonedDateTime
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

@Composable
fun ChatScreen(state: AppState) {
    val chat = state.chat
    val thread = chat.open ?: return
    val photo = state.pictures.photo
    var link by remember { mutableStateOf("") }
    var searching by remember { mutableStateOf(false) }
    var query by remember { mutableStateOf("") }
    var forwardText by remember { mutableStateOf("") }

    LaunchedEffect(thread.id, thread.unread) {
        if (thread.unread) state.markOpened(thread.id)
    }
    // With every new message, because its sender can be new too.
    LaunchedEffect(thread.id, thread.messages) {
        if (thread.isGroup) state.core.loadSenderPictures(thread.id)
    }
    val tg = LocalTelegram.current
    Column(
        Modifier
            .fillMaxSize()
            .background(tg.chatBg)
            // TalkBack must not reach the messages behind a photo.
            .then(if (photo != null) Modifier.clearAndSetSemantics {} else Modifier),
    ) {
        ChatTitle(state, thread, onSearch = {
            searching = !searching
            if (!searching) query = ""
        })
        if (searching) {
            Row(
                Modifier.fillMaxWidth().background(tg.headerBg).padding(horizontal = 12.dp, vertical = 6.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Box(Modifier.weight(1f)) {
                    SearchField(query, "Tìm trong đoạn chat...") { query = it }
                }
                TextButton({ searching = false; query = "" }) {
                    Text(stringResource(R.string.cancel), color = tg.headerAccent)
                }
            }
            HorizontalDivider(thickness = 0.5.dp, color = tg.divider)
        }
        if (state.inbox.liveDown || state.inbox.loadFailed) {
            Text(
                stringResource(if (state.inbox.liveDown) R.string.live_down else R.string.load_failed),
                Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 4.dp),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                fontSize = 14.sp,
                textAlign = TextAlign.Center,
            )
        }
        Messages(state, thread, query, Modifier.weight(1f), onLink = { link = it }, onForward = { forwardText = it })
        Column(
            Modifier
                .fillMaxWidth()
                .background(tg.composerBg)
                .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Bottom)),
        ) {
            HorizontalDivider(thickness = 0.5.dp, color = MaterialTheme.colorScheme.outlineVariant)
            SaveQuestion(state.downloads)
            SendFailureText(state)
            Attachment(state, thread)
            ReplyStrip(state.chat, thread)
            MessageBox(state, thread.id)
            if (state.stickers.open) StickerPanel(state)
        }
    }
    if (link.isNotEmpty()) LinkDialog(link) { link = "" }
    if (forwardText.isNotEmpty()) ForwardDialog(state, forwardText) { forwardText = "" }
    if (photo != null) PhotoView(photo, state.pictures::closePhoto)
}

@Composable
private fun ChatTitle(state: AppState, thread: Conversation, onSearch: () -> Unit) {
    val focus = LocalFocusManager.current
    val tg = LocalTelegram.current
    Column(Modifier.fillMaxWidth().background(tg.headerBg)) {
        Row(
            Modifier
                .fillMaxWidth()
                .screenPadding()
                .padding(horizontal = 4.dp, vertical = 6.dp),
            horizontalArrangement = Arrangement.spacedBy(4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            CompositionLocalProvider(LocalContentColor provides tg.headerAccent) {
                BackButton(state::back)
            }
            if (!thread.isGroup && thread.loadsOlder) { // My Cloud
                Column(Modifier.weight(1f), horizontalAlignment = Alignment.CenterHorizontally) {
                    Text(
                        thread.title,
                        color = tg.headerFg,
                        fontSize = 17.sp,
                        fontWeight = FontWeight.SemiBold,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
                Box(Modifier.padding(end = 8.dp)) { ConversationAvatar(state, thread, 36.dp) }
            } else {
                Column(
                    Modifier
                        .weight(1f)
                        .clip(RoundedCornerShape(8.dp))
                        .clickable(!thread.isGroup || !state.busy, role = Role.Button) {
                            focus.clearFocus()
                            if (!thread.isGroup) {
                                state.openProfile(thread.id, thread.title)
                            } else if (state.core.loadMembers(thread.id)) {
                                state.members.loading()
                                state.open(Screen.MEMBERS)
                            }
                        }
                        .heightIn(min = 44.dp),
                    horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.Center,
                ) {
                    Text(
                        thread.title,
                        color = tg.headerFg,
                        fontSize = 17.sp,
                        lineHeight = 20.sp,
                        fontWeight = FontWeight.SemiBold,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                    Text(
                        stringResource(if (thread.isGroup) R.string.see_members else R.string.see_profile),
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        fontSize = 12.sp,
                    )
                }
                IconButton(onSearch, Modifier.size(38.dp)) {
                    Icon(Symbols.search, stringResource(R.string.search), tint = tg.headerAccent)
                }
                if (!thread.isGroup && thread.title != UNKNOWN_CONTACT) {
                    IconButton(askMicrophone { state.calls.start(thread.id, allowed = it) }, Modifier.size(38.dp)) {
                        Icon(Symbols.call, stringResource(R.string.call_start), tint = tg.headerAccent)
                    }
                }
                Box(Modifier.padding(end = 8.dp)) { ConversationAvatar(state, thread, 36.dp) }
            }
        }
        HorizontalDivider(thickness = 0.5.dp, color = tg.divider)
    }
}

@Composable
private fun Messages(
    state: AppState,
    thread: Conversation,
    query: String,
    modifier: Modifier,
    onLink: (String) -> Unit,
    onForward: (String) -> Unit,
) {
    val list = rememberLazyListState()
    val today = stringResource(R.string.today)
    val yesterday = stringResource(R.string.yesterday)
    val rows = remember(thread.messages, today, query) {
        val now = ZonedDateTime.now()
        val filtered = if (query.isBlank()) thread.messages else thread.messages.filter { titleMatches(it.text, query) }
        chatRows(filtered) { dayLabel(it, now, today, yesterday) }.asReversed()
    }
    // The list starts at the bottom, so the newest message is its first item.
    val atNewest by remember { derivedStateOf { list.firstVisibleItemIndex == 0 } }
    var unseen by remember { mutableStateOf(false) }
    FollowNewest(list, rows) { unseen = true }
    LaunchedEffect(atNewest) {
        if (atNewest) unseen = false
    }
    LaunchedEffect(thread.id) {
        // Not again for the same number of messages, so a page that adds nothing cannot start an endless loop.
        snapshotFlow {
            val shown = list.layoutInfo
            val nearOldest = (shown.visibleItemsInfo.lastOrNull()?.index ?: 0) >= shown.totalItemsCount - 6
            nearOldest to shown.totalItemsCount
        }.collect { (nearOldest, count) ->
            if (nearOldest && count > 0 && !state.chat.olderFailed) state.chat.loadOlder()
        }
    }

    Box(modifier.fillMaxWidth(), contentAlignment = Alignment.BottomCenter) {
        val scope = rememberCoroutineScope()
        LazyColumn(
            Modifier.fillMaxSize(),
            list,
            contentPadding = PaddingValues(horizontal = 10.dp, vertical = 8.dp),
            reverseLayout = true,
            verticalArrangement = Arrangement.spacedBy(3.dp, Alignment.Top), // few messages start at the top
        ) {
            items(rows, key = { it.key }) { row ->
                MessageRow(row, state, onLink, onForward) { quote ->
                    val target = rows.indexOfFirst { it.message.text == quote.text }
                    if (target >= 0) scope.launch { list.animateScrollToItem(target) }
                }
            }
            item(key = "older") { OlderNote(state.chat, thread) }
        }
        if (unseen) {
            Button({ scope.launch { list.animateScrollToItem(0) } }, Modifier.padding(8.dp).heightIn(min = 48.dp)) {
                Text(stringResource(R.string.new_messages))
            }
        } else if (!atNewest && rows.size > 3) {
            FilledIconButton(
                { scope.launch { list.animateScrollToItem(0) } },
                Modifier.align(Alignment.BottomEnd).padding(12.dp).size(42.dp),
                colors = IconButtonDefaults.filledIconButtonColors(
                    containerColor = LocalTelegram.current.headerBg,
                    contentColor = LocalTelegram.current.headerAccent,
                ),
            ) {
                Text("↓", fontSize = 20.sp, fontWeight = FontWeight.Bold)
            }
        }
    }
}

/** Keeps the newest message in view if it was, or if the user just sent it. Otherwise tells that there are new ones. */
@Composable
private fun FollowNewest(list: LazyListState, rows: List<ChatRow>, onUnseen: () -> Unit) {
    val newest = rows.firstOrNull() ?: return
    var last by remember { mutableStateOf(newest.key to rows.size) }
    SideEffect { // before the list is laid out again, so it still tells where it was
        val (key, count) = last
        last = newest.key to rows.size
        when {
            key == newest.key -> {}
            list.firstVisibleItemIndex == 0 || newest.message.sending -> list.requestScrollToItem(0)
            // A confirmed message gets another key, and one that failed goes away. Neither is new.
            !newest.message.fromMe && rows.size > count -> onUnseen()
        }
    }
}

@Composable
private fun OlderNote(chat: ChatState, thread: Conversation) {
    if (chat.olderFailed) {
        WideButton(stringResource(R.string.older_failed), chat::loadOlder)
        return
    }
    val text = when {
        !thread.loadsOlder -> R.string.older_not_available
        chat.olderLoading -> R.string.older_loading
        chat.olderDone -> R.string.older_done
        else -> null
    }
    Text(
        text?.let { stringResource(it) }.orEmpty(),
        Modifier.fillMaxWidth().heightIn(min = 48.dp).padding(vertical = 12.dp),
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        fontSize = 14.sp,
        textAlign = TextAlign.Center,
    )
}

@Composable
private fun MessageRow(
    row: ChatRow,
    state: AppState,
    onLink: (String) -> Unit,
    onForward: (String) -> Unit,
    onQuoteClick: (Quote) -> Unit,
) {
    val fromMe = row.message.fromMe
    Column(Modifier.fillMaxWidth().padding(top = if (row.first) 6.dp else 0.dp)) {
        if (row.day.isNotEmpty()) {
            val tg = LocalTelegram.current
            Box(Modifier.fillMaxWidth().padding(vertical = 8.dp), contentAlignment = Alignment.Center) {
                Text(
                    row.day,
                    Modifier
                        .background(tg.datePillBg, RoundedCornerShape(12.dp))
                        .padding(horizontal = 12.dp, vertical = 3.dp),
                    color = tg.datePillFg,
                    fontSize = 13.sp,
                    fontWeight = FontWeight.Medium,
                )
            }
        }
        Box {
            val inGroup = row.message.sender.isNotEmpty()
            if (inGroup && row.first) {
                Avatar(row.message.sender, picture = loaded(state.pictures, row.message.avatar, afterMs = 300), size = 32.dp)
            }
            Bubble(
                row.message,
                row.first,
                state,
                onLink,
                onForward,
                onQuoteClick,
                Modifier
                    .fillMaxWidth()
                    // Beside the avatar a photo needs more of the width.
                    .padding(start = if (fromMe) 48.dp else if (inGroup) 40.dp else 0.dp, end = if (fromMe) 0.dp else if (inGroup) 16.dp else 48.dp)
                    .wrapContentWidth(if (fromMe) Alignment.End else Alignment.Start),
            )
        }
    }
}

@Composable
private fun Bubble(
    message: Message,
    first: Boolean,
    state: AppState,
    onLink: (String) -> Unit,
    onForward: (String) -> Unit,
    onQuoteClick: (Quote) -> Unit,
    modifier: Modifier,
) {
    val colors = MaterialTheme.colorScheme
    val context = LocalContext.current
    var copied by remember { mutableStateOf(false) }
    var menu by remember { mutableStateOf(false) }
    var asking by remember { mutableStateOf(false) }
    if (copied) {
        LaunchedEffect(Unit) {
            delay(2000)
            copied = false
        }
    }
    // What the core writes for a picture or file without a text of its own.
    val onlyPicture = message.text == "[Photo]" || message.text == "[Sticker]" ||
        message.file != null && (message.text == "[File]" || message.text == "[Video]")
    val time = when {
        copied -> stringResource(R.string.copied)
        message.id == state.chat.recalling -> stringResource(R.string.recalling)
        message.id == state.chat.reacting -> stringResource(R.string.reacting)
        message.sending -> state.chat.uploaded?.let { stringResource(R.string.uploading, it) } ?: stringResource(R.string.sending)
        else -> clock(message.tsMs)
    }
    val copyText = {
        copy(context, message.text)
        copied = true
    }
    val hasMenu = message.canReply || message.canRecall
    // Without the menu there is only one thing to do.
    val onHold: (() -> Unit)? = if (hasMenu) ({ menu = true }) else copyText.takeUnless { onlyPicture }
    val copyOrOpen = if (onHold == null) {
        Modifier
    } else {
        Modifier.combinedClickable(
            onLongClickLabel = stringResource(if (hasMenu) R.string.message_options else R.string.copy),
            onLongClick = onHold,
            onClickLabel = if (message.link.isEmpty()) null else stringResource(R.string.show_link),
            onClick = { if (message.link.isNotEmpty()) onLink(message.link) },
        )
    }
    val quote = message.quote
    val quoted = quote?.let { stringResource(R.string.reply_to, quoteSender(it), it.text) }.orEmpty()
    // TalkBack users cannot see on which side a message is. A picture, file or card keeps its own description.
    val reactions = spokenReactions(message)
    val spoken = listOf(spoken(message, message.text), quoted, reactions, time).filter { it.isNotEmpty() }.joinToString()
    val asOne = if (message.picture.isEmpty() && message.file == null && message.card == Card()) Modifier.clearAndSetSemantics { contentDescription = spoken } else Modifier
    val tg = LocalTelegram.current
    val bubbleShape = RoundedCornerShape(
        topStart = 18.dp,
        topEnd = 18.dp,
        bottomStart = if (message.fromMe) 18.dp else 4.dp,
        bottomEnd = if (message.fromMe) 4.dp else 18.dp,
    )
    Box(modifier) {
        Column(
            Modifier
                .clip(bubbleShape)
                .background(if (message.fromMe) tg.outBubble else tg.inBubble)
                .then(copyOrOpen)
                .then(asOne)
                .padding(horizontal = 11.dp, vertical = 7.dp),
            verticalArrangement = Arrangement.spacedBy(2.dp),
        ) {
            if (first && message.sender.isNotEmpty()) {
                Text(
                    message.sender,
                    Modifier.clearAndSetSemantics {}, // `spoken` says it
                    color = telegramAvatarColor(message.sender),
                    fontSize = 14.sp,
                    lineHeight = 19.sp,
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            if (quote != null) {
                QuoteText(
                    quoteSender(quote),
                    quote.text,
                    Modifier
                        .clip(RoundedCornerShape(6.dp))
                        .background(colors.primary.copy(alpha = 0.10f))
                        .clickable { onQuoteClick(quote) }
                        .padding(end = 8.dp, top = 4.dp, bottom = 4.dp),
                )
            }
            if (message.picture.isNotEmpty()) ChatPicture(message, state.pictures, onHold)
            if (message.file != null) FileRow(message, message.file, state)
            val textColor = if (message.fromMe) tg.outText else tg.inText
            val hasCard = message.card.parts.isNotEmpty()
            val showText = message.text.isNotBlank() &&
                (message.picture.isEmpty() && message.file == null || !onlyPicture) &&
                (!hasCard || (message.text != "[Attachment]" && message.text != "[Link]" && message.text != message.card.parts.first().title && message.text != message.card.parts.first().text))
            if (showText) {
                val msgSp = LocalAppearance.current.fontSize.sp
                Text(message.text, color = textColor, fontSize = msgSp.sp, lineHeight = (msgSp + 5).sp)
            }
            if (hasCard) {
                CardParts(message.card.parts, state.pictures, textColor, onLink)
            }
            if (message.link.isNotEmpty()) {
                Text(stringResource(R.string.show_link), color = colors.primary, fontWeight = FontWeight.SemiBold)
            }
            if (message.card.buttons.isNotEmpty()) CardButtons(message.card.buttons, state.chat, textColor, onLink)
            if (reactions.isNotEmpty()) Reactions(message, reactions)
            if (time.isNotEmpty()) {
                Text(
                    time,
                    Modifier.align(Alignment.End),
                    color = if (message.fromMe) tg.outTime else tg.inTime,
                    fontSize = 12.sp,
                    lineHeight = 15.sp,
                )
            }
        }
        // A notice from Zalo can recall the message while one of these is open.
        DropdownMenu(menu && hasMenu, { menu = false }) {
            if (message.canReply) {
                ReactionPicker(message, enabled = !state.chat.isBusy) { emoji, on ->
                    menu = false
                    state.chat.react(message, emoji, on)
                }
                DropdownMenuItem({ Text(stringResource(R.string.reply)) }, {
                    menu = false
                    state.stickers.close()
                    state.chat.reply(message)
                })
            }
            if (!onlyPicture) {
                DropdownMenuItem({ Text(stringResource(R.string.copy)) }, {
                    menu = false
                    copyText()
                })
                DropdownMenuItem({ Text("Chuyển tiếp") }, {
                    menu = false
                    onForward(message.text)
                })
                DropdownMenuItem({ Text("Chia sẻ") }, {
                    menu = false
                    val share = Intent(Intent.ACTION_SEND).apply {
                        type = "text/plain"
                        putExtra(Intent.EXTRA_TEXT, message.text)
                    }
                    context.startActivity(Intent.createChooser(share, null))
                })
            }
            if (message.canRecall) {
                DropdownMenuItem({ Text(stringResource(R.string.recall)) }, {
                    menu = false
                    asking = true
                }, enabled = !state.chat.isBusy)
            }
        }
    }
    if (asking && message.canRecall) {
        RecallDialog(enabled = !state.chat.isBusy, { asking = false }) {
            asking = false
            state.chat.recall(message)
        }
    }
}

/** The only ones that the core sends. */
private val REACTIONS = listOf("👍", "❤️", "😆", "😮", "😢", "😡")

/** A tap on the user's own reaction takes it back. */
@Composable
private fun ReactionPicker(message: Message, enabled: Boolean, onPick: (emoji: String, on: Boolean) -> Unit) {
    Row(Modifier.width(280.dp)) {
        for (emoji in REACTIONS) {
            val mine = message.reactions.any { it.emoji == emoji && it.mine }
            Box(
                Modifier
                    .weight(1f)
                    .height(48.dp)
                    .background(if (mine) MaterialTheme.colorScheme.secondaryContainer else Color.Transparent, RoundedCornerShape(12.dp))
                    .toggleable(mine, enabled = enabled, role = Role.Checkbox) { onPick(emoji, it) },
                contentAlignment = Alignment.Center,
            ) {
                Text(emoji, fontSize = 24.sp, maxLines = 1)
            }
        }
    }
}

@Composable
private fun Reactions(message: Message, spoken: String) {
    val colors = MaterialTheme.colorScheme
    FlowRow(
        Modifier.padding(vertical = 2.dp).clearAndSetSemantics { contentDescription = spoken },
        horizontalArrangement = Arrangement.spacedBy(4.dp),
        verticalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        for (reaction in message.reactions) {
            Text(
                "${reaction.emoji} ${reaction.count}",
                Modifier
                    .background(if (reaction.mine) colors.primary else colors.surface, RoundedCornerShape(12.dp))
                    .padding(horizontal = 8.dp, vertical = 2.dp),
                color = if (reaction.mine) colors.onPrimary else colors.onSurface,
                fontSize = 14.sp,
                lineHeight = 20.sp,
            )
        }
    }
}

@Composable
private fun spokenReactions(message: Message): String {
    if (message.reactions.isEmpty()) return ""
    val you = stringResource(R.string.you)
    val all = message.reactions.joinToString { "${it.emoji} ${it.count}" + if (it.mine) " ($you)" else "" }
    return stringResource(R.string.reactions, all)
}

@Composable
private fun quoteSender(quote: Quote) = if (quote.fromMe) stringResource(R.string.you) else quote.sender

@Composable
private fun QuoteText(sender: String, text: String, modifier: Modifier) {
    val colors = MaterialTheme.colorScheme
    Row(modifier.height(IntrinsicSize.Min), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Box(Modifier.width(3.dp).fillMaxHeight().background(colors.primary, RoundedCornerShape(2.dp)))
        Column {
            if (sender.isNotEmpty()) {
                Text(
                    sender,
                    color = colors.primary,
                    fontSize = 13.sp,
                    lineHeight = 18.sp,
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            Text(text, color = colors.onSurfaceVariant, fontSize = 13.sp, lineHeight = 18.sp, maxLines = 2, overflow = TextOverflow.Ellipsis)
        }
    }
}

/** The message that the draft replies to. */
@Composable
private fun ReplyStrip(chat: ChatState, thread: Conversation) {
    val message = chat.replyTo ?: return
    val sender = if (message.fromMe) stringResource(R.string.you) else message.sender.ifEmpty { thread.title }
    Row(verticalAlignment = Alignment.CenterVertically) {
        QuoteText(stringResource(R.string.replying_to, sender), message.text, Modifier.weight(1f).padding(horizontal = 4.dp))
        IconButton({ chat.reply(null) }, Modifier.size(48.dp)) { Icon(Symbols.close, stringResource(R.string.cancel_reply)) }
    }
}

@Composable
private fun RecallDialog(enabled: Boolean, onClose: () -> Unit, onRecall: () -> Unit) {
    AlertDialog(
        onDismissRequest = onClose,
        title = { Text(stringResource(R.string.recall_question)) },
        text = { Text(stringResource(R.string.recall_note)) },
        confirmButton = { TextButton(onRecall, enabled = enabled) { Text(stringResource(R.string.recall)) } },
        dismissButton = { TextButton(onClose) { Text(stringResource(R.string.cancel)) } },
    )
}

@Composable
fun spoken(message: Message, text: String) =
    when {
        message.fromMe -> "${stringResource(R.string.you)}: $text"
        message.sender.isNotEmpty() -> "${message.sender}: $text" // the name is drawn only above the first of several
        else -> text
    }

/** The box has its size from the start, so loading a picture does not move the messages. */
@Composable
private fun ChatPicture(message: Message, pictures: PictureState, onHold: (() -> Unit)?) {
    val focus = LocalFocusManager.current
    val picture = pictures[message.picture]
    val isSticker = message.text == "[Sticker]"
    LaunchedEffect(message.picture, picture == null) { pictures.show(message.picture) }
    val spoken = spoken(message, stringResource(if (isSticker) R.string.sticker else R.string.photo))
    val onClick: (() -> Unit)? = when {
        picture == Picture.Failed -> pictures::retry
        picture is Picture.Loaded && !isSticker -> ({
            focus.clearFocus()
            pictures.openPhoto(message.picture)
        })
        else -> null
    }
    val label = stringResource(if (picture == Picture.Failed) R.string.try_again else R.string.open_photo)
    Box(
        Modifier
            .size(if (isSticker) 130.dp else 240.dp)
            .then(if (onClick != null) Modifier.combinedClickable(onClickLabel = label, role = Role.Button, onLongClick = onHold, onClick = onClick) else Modifier)
            .semantics { contentDescription = spoken },
        contentAlignment = Alignment.Center,
    ) {
        if (picture is Picture.Loaded) {
            Image(picture.image, contentDescription = null, Modifier.fillMaxSize())
        } else {
            Text(
                stringResource(if (picture == Picture.Failed) R.string.picture_failed else R.string.picture_loading),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                fontSize = 14.sp,
                textAlign = TextAlign.Center,
            )
        }
    }
}

@Composable
private fun MessageBox(state: AppState, threadId: Long) {
    val chat = state.chat
    val focus = LocalFocusManager.current
    val draft = chat.draft(threadId)
    val colors = MaterialTheme.colorScheme
    Row(
        Modifier.padding(horizontal = 6.dp, vertical = 4.dp),
        horizontalArrangement = Arrangement.spacedBy(4.dp),
        verticalAlignment = Alignment.Bottom,
    ) {
        // Text needs the width, only one message is sent at a time, and only text can be a reply.
        val empty = draft.text.isBlank() && !chat.isBusy && chat.replyTo == null
        if (empty) {
            Row {
                AttachButton(state.attach) {
                    focus.clearFocus()
                    state.stickers.close()
                }
                IconButton({
                    focus.clearFocus()
                    state.stickers.toggle()
                }) { Icon(Symbols.sticker, stringResource(R.string.stickers), tint = colors.onSurfaceVariant) }
            }
        }
        TextField(
            draft,
            Modifier.weight(1f).heightIn(min = 48.dp).onFocusChanged { if (it.isFocused) state.stickers.close() },
            placeholder = { Text(stringResource(R.string.message), color = colors.onSurfaceVariant) },
            lineLimits = TextFieldLineLimits.MultiLine(maxHeightInLines = 4),
            keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences),
            shape = RoundedCornerShape(24.dp),
            colors = TextFieldDefaults.colors(
                focusedContainerColor = Color.Transparent,
                unfocusedContainerColor = Color.Transparent,
                focusedIndicatorColor = Color.Transparent,
                unfocusedIndicatorColor = Color.Transparent,
            ),
            contentPadding = PaddingValues(horizontal = 12.dp, vertical = 12.dp),
        )
        if (!empty) {
            FilledIconButton(
                chat::send,
                Modifier.size(44.dp),
                enabled = !chat.isBusy && draft.text.isNotBlank(),
                colors = IconButtonDefaults.filledIconButtonColors(
                    containerColor = colors.primary,
                    contentColor = Color.White,
                ),
            ) {
                Icon(Symbols.send, stringResource(if (chat.sending) R.string.sending else R.string.send))
            }
        }
    }
}

/** Why the last message was not sent, also on the inbox and in other conversations. */
@Composable
fun SendFailureText(state: AppState) {
    val failure = state.chat.failure ?: return
    val here = state.screen == Screen.THREAD && failure.threadId == state.chat.open?.id
    Text(
        if (here) failure.error else stringResource(R.string.message_to, failure.title, failure.error),
        Modifier.semantics { liveRegion = LiveRegionMode.Polite },
        color = MaterialTheme.colorScheme.error,
    )
}

/** Shows the whole address before anything opens it, because the text of a message can hide where it leads. */
@Composable
private fun LinkDialog(link: String, onClose: () -> Unit) {
    val context = LocalContext.current
    var failed by remember { mutableStateOf(false) }
    AlertDialog(
        onDismissRequest = onClose,
        title = { Text(stringResource(R.string.open_link)) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState())) {
                Text(link, color = MaterialTheme.colorScheme.onSurface)
                if (failed) Text(stringResource(R.string.no_browser), color = MaterialTheme.colorScheme.error)
            }
        },
        confirmButton = {
            TextButton({
                try {
                    context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(link)))
                    onClose()
                } catch (_: ActivityNotFoundException) {
                    failed = true
                }
            }) { Text(stringResource(R.string.open)) }
        },
        dismissButton = {
            TextButton({
                copy(context, link)
                onClose()
            }) { Text(stringResource(R.string.copy)) }
            TextButton(onClose) { Text(stringResource(R.string.close)) }
        },
    )
}

@Composable
private fun ForwardDialog(state: AppState, text: String, onClose: () -> Unit) {
    AlertDialog(
        onDismissRequest = onClose,
        title = { Text("Chuyển tiếp tin nhắn") },
        text = {
            LazyColumn(Modifier.heightIn(max = 320.dp)) {
                items(state.inbox.conversations, key = { "${it.isGroup} ${it.id}" }) { conv ->
                    Row(
                        Modifier
                            .fillMaxWidth()
                            .clickable {
                                state.chat.draft(conv.id).setTextAndPlaceCursorAtEnd(text)
                                state.openThread(conv)
                                onClose()
                            }
                            .padding(vertical = 8.dp),
                        horizontalArrangement = Arrangement.spacedBy(10.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        ConversationAvatar(state, conv, 36.dp)
                        Text(conv.title, maxLines = 1, overflow = TextOverflow.Ellipsis, fontSize = 15.sp)
                    }
                }
            }
        },
        confirmButton = {},
        dismissButton = { TextButton(onClose) { Text(stringResource(R.string.cancel)) } },
    )
}

@Composable
fun PhotoView(photo: Photo, onClose: () -> Unit) {
    BackHandler(onBack = onClose)
    val context = LocalContext.current
    var scale by remember(photo) { mutableFloatStateOf(1f) }
    var offset by remember(photo) { mutableStateOf(Offset.Zero) }
    var saved by remember(photo) { mutableStateOf(false) }

    // The empty click keeps touches from the messages behind it.
    Box(Modifier.fillMaxSize().background(Color.Black).clickable(interactionSource = null, indication = null) {}) {
        if (photo.image != null) {
            Image(
                photo.image,
                stringResource(R.string.photo),
                Modifier
                    .fillMaxSize()
                    .pointerInput(photo) {
                        detectTransformGestures { _, pan, zoom, _ ->
                            val next = (scale * zoom).coerceIn(1f, 5f)
                            scale = next
                            offset = if (next > 1f) offset + pan else Offset.Zero
                        }
                    }
                    .pointerInput(photo) {
                        detectTapGestures(onDoubleTap = {
                            if (scale > 1.2f) {
                                scale = 1f
                                offset = Offset.Zero
                            } else {
                                scale = 2.5f
                            }
                        })
                    }
                    .graphicsLayer(
                        scaleX = scale,
                        scaleY = scale,
                        translationX = offset.x,
                        translationY = offset.y,
                    ),
            )
        }
        CompositionLocalProvider(LocalContentColor provides Color.White) {
            Row(
                Modifier.fillMaxWidth().screenPadding().padding(12.dp),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                BackButton(onClose)
                if (photo.image != null) {
                    TextButton({
                        if (savePhotoToGallery(context, photo.image.asAndroidBitmap())) saved = true
                    }) {
                        Text(if (saved) "Đã lưu ảnh ✓" else "Lưu ảnh", color = Color.White, fontWeight = FontWeight.SemiBold)
                    }
                }
            }
        }
    }
}

private fun savePhotoToGallery(context: Context, bitmap: Bitmap): Boolean {
    return try {
        val values = ContentValues().apply {
            put(MediaStore.Images.Media.DISPLAY_NAME, "zrust_${System.currentTimeMillis()}.jpg")
            put(MediaStore.Images.Media.MIME_TYPE, "image/jpeg")
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                put(MediaStore.Images.Media.RELATIVE_PATH, "${Environment.DIRECTORY_PICTURES}/zrust")
            }
        }
        val uri = context.contentResolver.insert(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, values) ?: return false
        context.contentResolver.openOutputStream(uri)?.use { bitmap.compress(Bitmap.CompressFormat.JPEG, 95, it) }
        true
    } catch (_: Exception) {
        false
    }
}

private fun copy(context: Context, text: String) {
    context.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("", text))
}
