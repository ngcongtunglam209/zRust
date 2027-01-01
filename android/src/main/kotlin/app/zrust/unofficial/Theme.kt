package app.zrust.unofficial

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.sp
import kotlin.math.abs

/** Telegram-inspired palette for light and night modes. */
data class TelegramPalette(
    val headerBg: Color,
    val headerFg: Color,
    val chatBg: Color,
    val outBubble: Color,
    val outText: Color,
    val outTime: Color,
    val inBubble: Color,
    val inText: Color,
    val inTime: Color,
    val datePillBg: Color,
    val datePillFg: Color,
    val unreadBadge: Color,
    val unreadBadgeMuted: Color,
    val composerBg: Color,
)

private val TelegramLight = TelegramPalette(
    headerBg = Color(0xFF517DA2),
    headerFg = Color(0xFFFFFFFF),
    chatBg = Color(0xFFE4ECF2),
    outBubble = Color(0xFFEFFDDE),
    outText = Color(0xFF000000),
    outTime = Color(0xFF5DB057),
    inBubble = Color(0xFFFFFFFF),
    inText = Color(0xFF000000),
    inTime = Color(0xFF8E99A2),
    datePillBg = Color(0x664A657A),
    datePillFg = Color(0xFFFFFFFF),
    unreadBadge = Color(0xFF3390EC),
    unreadBadgeMuted = Color(0xFFC4C9CC),
    composerBg = Color(0xFFFFFFFF),
)

private val TelegramDark = TelegramPalette(
    headerBg = Color(0xFF212D3B),
    headerFg = Color(0xFFF5F5F5),
    chatBg = Color(0xFF0E1621),
    outBubble = Color(0xFF2B5278),
    outText = Color(0xFFF5F5F5),
    outTime = Color(0xFF7EA4C7),
    inBubble = Color(0xFF182533),
    inText = Color(0xFFF5F5F5),
    inTime = Color(0xFF6C7F93),
    datePillBg = Color(0x99182533),
    datePillFg = Color(0xFFE5ECF4),
    unreadBadge = Color(0xFF5288C1),
    unreadBadgeMuted = Color(0xFF3E5266),
    composerBg = Color(0xFF17212B),
)

val LocalTelegram = staticCompositionLocalOf { TelegramLight }

private val AVATAR_COLORS = listOf(
    Color(0xFFE17076), // red
    Color(0xFFEEA35E), // orange
    Color(0xFFA695E7), // violet
    Color(0xFF7BC862), // green
    Color(0xFF6EC9CB), // cyan
    Color(0xFF65AADD), // blue
    Color(0xFFEE7AAE), // pink
)

/** Deterministic Telegram-style avatar color for a name. */
fun telegramAvatarColor(name: String): Color {
    val key = name.trim()
    if (key.isEmpty() || key == UNKNOWN_CONTACT) return Color(0xFF8E99A2)
    return AVATAR_COLORS[abs(key.hashCode()) % AVATAR_COLORS.size]
}

/**
 * The colours of zrust, styled after Telegram (Light & Night Blue).
 */
@Composable
fun ZrustTheme(content: @Composable () -> Unit) {
    val dark = isSystemInDarkTheme()
    val tg = if (dark) TelegramDark else TelegramLight
    val scheme = if (dark) {
        darkColorScheme(
            primary = Color(0xFF5288C1),
            onPrimary = Color(0xFFFFFFFF),
            surface = Color(0xFF17212B),
            surfaceContainer = Color(0xFF202B36),
            onSurface = Color(0xFFF5F5F5),
            secondaryContainer = tg.outBubble,
            onSecondaryContainer = tg.outText,
            onSurfaceVariant = Color(0xFF7F91A4),
            outline = Color(0xFF7F91A4),
            outlineVariant = Color(0xFF101921),
            error = Color(0xFFFFB4AB),
        )
    } else {
        lightColorScheme(
            primary = Color(0xFF3390EC),
            onPrimary = Color(0xFFFFFFFF),
            surface = Color(0xFFFFFFFF),
            surfaceContainer = Color(0xFFF4F4F5),
            onSurface = Color(0xFF000000),
            secondaryContainer = tg.outBubble,
            onSecondaryContainer = tg.outText,
            onSurfaceVariant = Color(0xFF707579),
            outline = Color(0xFF707579),
            outlineVariant = Color(0xFFE2E5E9),
            error = Color(0xFFD32F2F),
        )
    }
    CompositionLocalProvider(LocalTelegram provides tg) {
        MaterialTheme(
            colorScheme = scheme,
            // Without Material's wide letter spacing, which costs names a few letters.
            typography = Typography().run { copy(bodyLarge = bodyLarge.copy(letterSpacing = 0.sp)) },
            content = content,
        )
    }
}
