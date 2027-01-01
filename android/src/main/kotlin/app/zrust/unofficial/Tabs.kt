package app.zrust.unofficial

import androidx.annotation.StringRes
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Badge
import androidx.compose.material3.BadgedBox
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.PathFillType
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.addPathNodes
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/** The screens with the bar at the bottom, in its order. A new tab is a line here and its screen in `App`. */
enum class Tab(
    val screen: Screen,
    @StringRes val label: Int,
    val icon: ImageVector,
    val selectedIcon: ImageVector,
) {
    MESSAGES(Screen.INBOX, R.string.messages, TabIcons.chatOutline, TabIcons.chatFilled),
    CONTACTS(Screen.FRIENDS, R.string.tab_contacts, TabIcons.contactsOutline, TabIcons.contactsFilled),
    ME(Screen.ME, R.string.tab_me, TabIcons.meOutline, TabIcons.meFilled),
}

private object TabIcons {
    private fun outline(path: String) = ImageVector.Builder(
        defaultWidth = 24.dp, defaultHeight = 24.dp, viewportWidth = 24f, viewportHeight = 24f,
    ).addPath(
        addPathNodes(path),
        stroke = SolidColor(Color.Black),
        strokeLineWidth = 1.85f,
        strokeLineCap = StrokeCap.Round,
        strokeLineJoin = StrokeJoin.Round,
    ).build()

    private fun filled(path: String) = ImageVector.Builder(
        defaultWidth = 24.dp, defaultHeight = 24.dp, viewportWidth = 24f, viewportHeight = 24f,
    ).addPath(
        addPathNodes(path),
        fill = SolidColor(Color.Black),
    ).build()

    val chatOutline = outline(
        "M 12 3.5 C 6.8 3.5 3 7 3 11.4 C 3 13.7 4 15.8 5.7 17.2 L 4.5 20.5 L 8.3 19.1 C 9.4 19.4 10.7 19.6 12 19.6 C 17.2 19.6 21 16 21 11.5 C 21 7 17.2 3.5 12 3.5 Z",
    )
    val chatFilled = filled(
        "M 12 3.5 C 6.8 3.5 3 7 3 11.4 C 3 13.7 4 15.8 5.7 17.2 L 4.5 20.5 L 8.3 19.1 C 9.4 19.4 10.7 19.6 12 19.6 C 17.2 19.6 21 16 21 11.5 C 21 7 17.2 3.5 12 3.5 Z",
    )

    val contactsOutline = outline(
        "M 12 11 A 3.5 3.5 0 1 0 12 4 A 3.5 3.5 0 1 0 12 11 M 5 19.5 C 5 16.2 8.1 14 12 14 C 15.9 14 19 16.2 19 19.5",
    )
    val contactsFilled = filled(
        "M 12 11.2 A 3.7 3.7 0 1 0 12 3.8 A 3.7 3.7 0 1 0 12 11.2 Z M 4.5 19.6 C 4.5 15.8 7.9 13.6 12 13.6 C 16.1 13.6 19.5 15.8 19.5 19.6 C 19.5 20.1 19.1 20.5 18.6 20.5 L 5.4 20.5 C 4.9 20.5 4.5 20.1 4.5 19.6 Z",
    )

    val meOutline = outline(
        "M 12 21 A 9 9 0 1 0 12 3 A 9 9 0 1 0 12 21 M 12 12.2 A 2.7 2.7 0 1 0 12 6.8 A 2.7 2.7 0 1 0 12 12.2 M 7.2 18.2 C 8.3 16.2 10 15.2 12 15.2 C 14 15.2 15.7 16.2 16.8 18.2",
    )
    val meFilled = ImageVector.Builder(
        defaultWidth = 24.dp, defaultHeight = 24.dp, viewportWidth = 24f, viewportHeight = 24f,
    ).addPath(
        // EvenOdd cuts the head and shoulders out of the circle so Icon tint leaves them transparent.
        addPathNodes(
            "M 12 2.8 A 9.2 9.2 0 1 0 12 21.2 A 9.2 9.2 0 1 0 12 2.8 Z " +
                "M 12 6.8 A 2.6 2.6 0 1 0 12 12 A 2.6 2.6 0 1 0 12 6.8 Z " +
                "M 6.8 18.2 C 7.9 15.6 9.8 14.4 12 14.4 C 14.2 14.4 16.1 15.6 17.2 18.2 C 15.8 19.6 14 20.4 12 20.4 C 10 20.4 8.2 19.6 6.8 18.2 Z",
        ),
        fill = SolidColor(Color.Black),
        pathFillType = PathFillType.EvenOdd,
    ).build()
}

@Composable
fun TabBar(state: AppState) {
    val colors = MaterialTheme.colorScheme
    val tg = LocalTelegram.current
    // A muted conversation keeps its dot in the list, but asks for no attention here.
    val unread = state.inbox.conversations.count { it.unread && !it.muted }
    Surface(color = tg.composerBg) {
        Column(Modifier.navigationBarsPadding()) {
            HorizontalDivider(thickness = 0.5.dp, color = tg.divider.copy(alpha = 0.6f))
            Row(
                Modifier
                    .fillMaxWidth()
                    .height(60.dp)
                    .padding(horizontal = 12.dp, vertical = 4.dp)
                    .selectableGroup(),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                for (tab in Tab.entries) {
                    val selected = state.screen == tab.screen
                    val tint by animateColorAsState(
                        targetValue = if (selected) colors.primary else colors.onSurfaceVariant,
                        animationSpec = tween(180),
                        label = "tabTint",
                    )
                    val pillBg by animateColorAsState(
                        targetValue = if (selected) colors.primary.copy(alpha = 0.12f) else Color.Transparent,
                        animationSpec = tween(180),
                        label = "tabPill",
                    )
                    val label = stringResource(tab.label)
                    Box(
                        Modifier
                            .weight(1f)
                            .clip(RoundedCornerShape(16.dp))
                            .background(pillBg)
                            .selectable(
                                selected = selected,
                                interactionSource = remember { MutableInteractionSource() },
                                indication = null,
                                role = Role.Tab,
                                onClick = { if (!selected) state.openTab(tab) },
                            )
                            .padding(vertical = 5.dp),
                        contentAlignment = Alignment.Center,
                    ) {
                        Column(
                            horizontalAlignment = Alignment.CenterHorizontally,
                            verticalArrangement = Arrangement.spacedBy(2.dp),
                        ) {
                            BadgedBox({ if (tab == Tab.MESSAGES && unread > 0) UnreadBadge(unread) }) {
                                Icon(
                                    imageVector = if (selected) tab.selectedIcon else tab.icon,
                                    contentDescription = null,
                                    tint = tint,
                                    modifier = Modifier.size(23.dp),
                                )
                            }
                            Text(
                                text = label,
                                color = tint,
                                fontSize = 11.sp,
                                lineHeight = 13.sp,
                                fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Medium,
                                maxLines = 1,
                            )
                        }
                    }
                }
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
