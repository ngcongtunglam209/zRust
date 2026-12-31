package app.zrust.unofficial

import android.os.Build
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.dynamicDarkColorScheme
import androidx.compose.material3.dynamicLightColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.sp

/**
 * The colours of zrust, with the phone's own accent colour from Android 12.
 * `surface` is the page, `surfaceContainer` a box on it, `onSurfaceVariant` quiet text,
 * `outlineVariant` lines and grey shapes, `secondaryContainer` a box of the user's own.
 */
@Composable
fun ZrustTheme(content: @Composable () -> Unit) {
    val dark = isSystemInDarkTheme()
    val context = LocalContext.current
    val base = when {
        Build.VERSION.SDK_INT >= Build.VERSION_CODES.S ->
            if (dark) dynamicDarkColorScheme(context) else dynamicLightColorScheme(context)
        dark -> darkColorScheme()
        else -> lightColorScheme()
    }
    val quiet = Color(if (dark) 0xFFB4BFCD else 0xFF475569)
    val box = Color(if (dark) 0xFF1D2228 else 0xFFFFFFFF)
    val text = Color(if (dark) 0xFFE6EAF0 else 0xFF0F172A)
    MaterialTheme(
        colorScheme = base.copy(
            surface = Color(if (dark) 0xFF111418 else 0xFFF4F7FB),
            surfaceContainer = box,
            onSurface = text,
            // Not the phone's own, which can be too light for the accent colour and quiet text on it.
            secondaryContainer = base.primary.copy(alpha = if (dark) 0.22f else 0.14f).compositeOver(box),
            onSecondaryContainer = text,
            onSurfaceVariant = quiet,
            outline = quiet,
            outlineVariant = Color(if (dark) 0xFF3B4552 else 0xFFDBE4F0),
            error = Color(if (dark) 0xFFFFB4AB else 0xFFB42318),
        ),
        // Without Material's wide letter spacing, which costs names a few letters.
        typography = Typography().run { copy(bodyLarge = bodyLarge.copy(letterSpacing = 0.sp)) },
        content = content,
    )
}
