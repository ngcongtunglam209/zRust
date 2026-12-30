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
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.sp

/**
 * The colours of the Slint interface, with the phone's own accent colour from Android 12.
 * `surface` is the page, `surfaceContainer` a box on it, `onSurfaceVariant` quiet text,
 * `outlineVariant` lines and grey shapes.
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
    MaterialTheme(
        colorScheme = base.copy(
            surface = Color(if (dark) 0xFF111418 else 0xFFF4F7FB),
            surfaceContainer = Color(if (dark) 0xFF1D2228 else 0xFFFFFFFF),
            onSurface = Color(if (dark) 0xFFE6EAF0 else 0xFF0F172A),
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
