package app.zrust.unofficial

import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Column
import androidx.compose.material3.Badge
import androidx.compose.material3.BadgedBox
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ShortNavigationBar
import androidx.compose.material3.ShortNavigationBarItem
import androidx.compose.material3.ShortNavigationBarItemDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp

/** The screens with the bar at the bottom, in its order. A new tab is a line here and its screen in `App`. */
enum class Tab(val screen: Screen, @StringRes val label: Int, val icon: ImageVector) {
    MESSAGES(Screen.INBOX, R.string.messages, Symbols.chat),
    CONTACTS(Screen.FRIENDS, R.string.tab_contacts, Symbols.contacts),
    ME(Screen.ME, R.string.tab_me, Symbols.person),
}

@Composable
fun TabBar(state: AppState) {
    val colors = MaterialTheme.colorScheme
    val tg = LocalTelegram.current
    // A muted conversation keeps its dot in the list, but asks for no attention here.
    val unread = state.inbox.conversations.count { it.unread && !it.muted }
    Column {
        HorizontalDivider(thickness = 0.5.dp, color = colors.outlineVariant)
        ShortNavigationBar(containerColor = tg.composerBg) {
            for (tab in Tab.entries) {
                val selected = state.screen == tab.screen
                ShortNavigationBarItem(
                    selected = selected,
                    onClick = { if (!selected) state.openTab(tab) },
                    icon = {
                        BadgedBox({ if (tab == Tab.MESSAGES && unread > 0) UnreadBadge(unread) }) {
                            Icon(tab.icon, contentDescription = null)
                        }
                    },
                    label = { Text(stringResource(tab.label), fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Normal) },
                    colors = ShortNavigationBarItemDefaults.colors(
                        selectedIconColor = colors.primary,
                        selectedTextColor = colors.primary,
                        unselectedIconColor = colors.onSurfaceVariant,
                        unselectedTextColor = colors.onSurfaceVariant,
                        selectedIndicatorColor = Color.Transparent,
                    ),
                )
            }
        }
    }
}

@Composable
private fun UnreadBadge(count: Int) {
    val spoken = pluralStringResource(R.plurals.unread_count, count, count)
    val tg = LocalTelegram.current
    Badge(
        Modifier.clearAndSetSemantics { contentDescription = spoken },
        containerColor = tg.unreadBadge,
        contentColor = Color.White,
    ) { Text("$count") }
}
