package app.zrust.unofficial.nativetest

import android.os.Build
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.dynamicDarkColorScheme
import androidx.compose.material3.dynamicLightColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.addPathNodes
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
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

// The same drawings as in ui/app.slint.
private val GROUP = symbol("M 9 11 A 3 3 0 1 0 9 5 A 3 3 0 1 0 9 11 M 3 19 A 6 5 0 0 1 15 19 M 15.5 5.5 A 3 3 0 0 1 15.5 10.5 M 17.5 14 A 6 5 0 0 1 21 19")
private val MY_CLOUD = symbol("M 7 18 A 4 4 0 0 1 7 10 A 5 5 0 0 1 16.5 9 A 4.5 4.5 0 0 1 17 18 Z")
private val PERSON = symbol("M 12 11 A 3.5 3.5 0 1 0 12 4 A 3.5 3.5 0 1 0 12 11 M 5 20 A 7 6 0 0 1 19 20")

private fun symbol(path: String) = ImageVector.Builder(
    defaultWidth = 24.dp, defaultHeight = 24.dp, viewportWidth = 24f, viewportHeight = 24f,
).addPath(addPathNodes(path), stroke = SolidColor(Color.Black), strokeLineWidth = 2f).build()

/** The colours of the Slint inbox, with the phone's own accent colour from Android 12. */
@Composable
fun InboxTheme(content: @Composable () -> Unit) {
    val dark = isSystemInDarkTheme()
    val context = LocalContext.current
    val base = when {
        Build.VERSION.SDK_INT >= Build.VERSION_CODES.S ->
            if (dark) dynamicDarkColorScheme(context) else dynamicLightColorScheme(context)
        dark -> darkColorScheme()
        else -> lightColorScheme()
    }
    val secondary = Color(if (dark) 0xFFB4BFCD else 0xFF475569)
    MaterialTheme(
        colorScheme = base.copy(
            surface = Color(if (dark) 0xFF111418 else 0xFFF4F7FB),
            onSurface = Color(if (dark) 0xFFE6EAF0 else 0xFF0F172A),
            onSurfaceVariant = secondary,
            outline = secondary,
            outlineVariant = Color(if (dark) 0xFF3B4552 else 0xFFDBE4F0),
        ),
        // Without Material's wide letter spacing, which costs names a few letters.
        typography = Typography().run { copy(bodyLarge = bodyLarge.copy(letterSpacing = 0.sp)) },
        content = content,
    )
}

/** The list of conversations; `null` while the first load runs. */
@Composable
fun Inbox(conversations: List<Conversation>?, now: ZonedDateTime, onOpen: (Conversation) -> Unit) {
    var search by rememberSaveable { mutableStateOf("") }
    val list = rememberLazyListState()

    Surface(Modifier.fillMaxSize()) {
        Column(
            Modifier
                .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal))
                .padding(start = 16.dp, top = 16.dp, end = 16.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Text(
                stringResource(R.string.messages),
                Modifier.semantics { heading() },
                fontSize = 32.sp,
                lineHeight = 40.sp,
                fontWeight = FontWeight.Bold,
            )
            Text(
                stringResource(R.string.signed_in_as, stringResource(R.string.test_account)),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                fontSize = 14.sp,
            )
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
            if (conversations == null) {
                LoadingRows()
                return@Column
            }
            val shown = remember(conversations, search) {
                conversations.filter { titleMatches(it.title, search) }
            }
            if (shown.isEmpty() && conversations.isNotEmpty()) {
                Text(stringResource(R.string.no_match))
            }
            LazyColumn(
                state = list,
                // Rows pass behind the navigation bar, and the last one stops above it or the keyboard.
                contentPadding = WindowInsets.safeDrawing.only(WindowInsetsSides.Bottom).asPaddingValues(),
            ) {
                items(shown, key = { "${it.isGroup} ${it.id}" }) { ConversationRow(it, now) { onOpen(it) } }
            }
        }
    }
}

/** TalkBack reads a row as one button: title, unread, last message, time. */
@Composable
private fun ConversationRow(item: Conversation, now: ZonedDateTime, onClick: () -> Unit) {
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    val time = timeLabel(item.lastTsMs, now, stringResource(R.string.yesterday))
    val spoken = listOfNotNull(
        item.title, if (item.unread) stringResource(R.string.unread) else null, item.preview, time,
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
            Avatar(item)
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

@Composable
private fun Avatar(item: Conversation) {
    Box(
        Modifier.size(40.dp).background(MaterialTheme.colorScheme.outlineVariant, CircleShape),
        contentAlignment = Alignment.Center,
    ) {
        val symbol = when {
            item.isGroup -> GROUP
            item.loadsOlder -> MY_CLOUD // of the chats that are not groups, only My Cloud does
            item.title.isBlank() || item.title == UNKNOWN_CONTACT -> PERSON
            else -> null
        }
        if (symbol != null) {
            Icon(symbol, contentDescription = null)
        } else {
            val title = item.title.trim()
            // The circle does not grow with the phone's text size, so the letter must not either.
            val size = with(LocalDensity.current) { 19.dp.toSp() }
            Text(
                title.substring(0, title.offsetByCodePoints(0, 1)).uppercase(),
                fontSize = size,
                lineHeight = size,
                fontWeight = FontWeight.SemiBold,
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
