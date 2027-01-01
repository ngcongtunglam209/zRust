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

/** Telegram iOS (iPhone) palette for Day and Night modes. */
data class TelegramPalette(
    val headerBg: Color,
    val headerFg: Color,
    val headerAccent: Color,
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
    val searchBg: Color,
    val divider: Color,
)

private val TelegramIosLight = TelegramPalette(
    headerBg = Color(0xFFF7F7F7),
    headerFg = Color(0xFF000000),
    headerAccent = Color(0xFF007AFF),
    chatBg = Color(0xFFDCE6F0),
    outBubble = Color(0xFFE1FEC6),
    outText = Color(0xFF000000),
    outTime = Color(0xFF51A84B),
    inBubble = Color(0xFFFFFFFF),
    inText = Color(0xFF000000),
    inTime = Color(0xFF8E8E93),
    datePillBg = Color(0x66485A6B),
    datePillFg = Color(0xFFFFFFFF),
    unreadBadge = Color(0xFF007AFF),
    unreadBadgeMuted = Color(0xFFC7C7CC),
    composerBg = Color(0xFFF7F7F7),
    searchBg = Color(0xFFEEEEEF),
    divider = Color(0xFFC6C6C8),
)

private val TelegramIosDark = TelegramPalette(
    headerBg = Color(0xFF1C1C1E),
    headerFg = Color(0xFFFFFFFF),
    headerAccent = Color(0xFF0A84FF),
    chatBg = Color(0xFF000000),
    outBubble = Color(0xFF0A84FF),
    outText = Color(0xFFFFFFFF),
    outTime = Color(0xCCFFFFFF),
    inBubble = Color(0xFF1C1C1E),
    inText = Color(0xFFFFFFFF),
    inTime = Color(0xFF8E8E93),
    datePillBg = Color(0xCC2C2C2E),
    datePillFg = Color(0xFFE5E5EA),
    unreadBadge = Color(0xFF0A84FF),
    unreadBadgeMuted = Color(0xFF48484A),
    composerBg = Color(0xFF1C1C1E),
    searchBg = Color(0xFF2C2C2E),
    divider = Color(0xFF38383A),
)

val LocalTelegram = staticCompositionLocalOf { TelegramIosLight }

private val AVATAR_COLORS = listOf(
    Color(0xFFFF5E57), // iOS coral red
    Color(0xFFFF9F43), // iOS orange
    Color(0xFF9B72F2), // iOS violet
    Color(0xFF4CD964), // iOS green
    Color(0xFF5AC8FA), // iOS sky
    Color(0xFF007AFF), // iOS blue
    Color(0xFFFF6B9D), // iOS pink
)

/** Deterministic Telegram iOS avatar color for a name. */
fun telegramAvatarColor(name: String): Color {
    val key = name.trim()
    if (key.isEmpty() || key == UNKNOWN_CONTACT) return Color(0xFF8E8E93)
    return AVATAR_COLORS[abs(key.hashCode()) % AVATAR_COLORS.size]
}

/**
 * The colours of zrust, styled after Telegram for iPhone (iOS Day & Night).
 */
@Composable
fun ZrustTheme(content: @Composable () -> Unit) {
    val dark = isSystemInDarkTheme()
    val tg = if (dark) TelegramIosDark else TelegramIosLight
    val scheme = if (dark) {
        darkColorScheme(
            primary = Color(0xFF0A84FF),
            onPrimary = Color(0xFFFFFFFF),
            surface = Color(0xFF000000),
            surfaceContainer = Color(0xFF1C1C1E),
            onSurface = Color(0xFFFFFFFF),
            secondaryContainer = tg.outBubble,
            onSecondaryContainer = tg.outText,
            onSurfaceVariant = Color(0xFF8E8E93),
            outline = Color(0xFF8E8E93),
            outlineVariant = Color(0xFF38383A),
            error = Color(0xFFFF453A),
        )
    } else {
        lightColorScheme(
            primary = Color(0xFF007AFF),
            onPrimary = Color(0xFFFFFFFF),
            surface = Color(0xFFFFFFFF),
            surfaceContainer = Color(0xFFF2F2F7),
            onSurface = Color(0xFF000000),
            secondaryContainer = tg.outBubble,
            onSecondaryContainer = tg.outText,
            onSurfaceVariant = Color(0xFF8E8E93),
            outline = Color(0xFF8E8E93),
            outlineVariant = Color(0xFFC6C6C8),
            error = Color(0xFFFF3B30),
        )
    }
    CompositionLocalProvider(LocalTelegram provides tg) {
        MaterialTheme(
            colorScheme = scheme,
            typography = Typography().run { copy(bodyLarge = bodyLarge.copy(letterSpacing = 0.sp)) },
            content = content,
        )
    }
}
