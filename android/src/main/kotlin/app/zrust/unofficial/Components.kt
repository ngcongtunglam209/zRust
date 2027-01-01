package app.zrust.unofficial

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Button
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextFieldColors
import androidx.compose.material3.TextFieldDefaults
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.addPathNodes
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/** The title of a person whose name is not known. Same as in `src/mobile.rs`. */
const val UNKNOWN_CONTACT = "Unknown contact"

/** Own drawings, on a 24 x 24 grid. */
object Symbols {
    val group = symbol("M 9 11 A 3 3 0 1 0 9 5 A 3 3 0 1 0 9 11 M 3 19 A 6 5 0 0 1 15 19 M 15.5 5.5 A 3 3 0 0 1 15.5 10.5 M 17.5 14 A 6 5 0 0 1 21 19")
    val myCloud = symbol("M 7 18 A 4 4 0 0 1 7 10 A 5 5 0 0 1 16.5 9 A 4.5 4.5 0 0 1 17 18 Z")
    val person = symbol("M 12 11 A 3.5 3.5 0 1 0 12 4 A 3.5 3.5 0 1 0 12 11 M 5 20 A 7 6 0 0 1 19 20")
    val attach = symbol("M 19 11 L 12 18 A 4.2 4.2 0 0 1 6 12 L 13.5 4.5 A 2.8 2.8 0 0 1 17.5 8.5 L 10.5 15.5")
    val sticker = symbol("M 12 21 A 9 9 0 1 0 12 3 A 9 9 0 1 0 12 21 M 9 9 L 9 11 M 15 9 L 15 11 M 8 14.5 A 4.6 4.6 0 0 0 16 14.5")
    val file = symbol("M 6 3 L 14 3 L 19 8 L 19 21 L 6 21 Z M 14 3 L 14 8 L 19 8")
    val video = symbol("M 3 6 L 15 6 L 15 18 L 3 18 Z M 15 11 L 21 7.5 L 21 16.5 L 15 13")
    val close = symbol("M 6 6 L 18 18 M 18 6 L 6 18")
    val chat = symbol("M 4 4 L 20 4 L 20 16 L 12 16 L 7 20.5 L 7 16 L 4 16 Z M 8 8.5 L 16 8.5 M 8 12 L 13 12")
    val contacts = symbol("M 6 3 L 20 3 L 20 21 L 6 21 Z M 3.5 8 L 8 8 M 3.5 16 L 8 16 M 13.5 11.5 A 2.2 2.2 0 1 0 13.5 7.1 A 2.2 2.2 0 1 0 13.5 11.5 M 9.8 17 A 3.7 3 0 0 1 17.2 17")
    val settings = symbol("M 12 18.5 A 6.5 6.5 0 1 0 12 5.5 A 6.5 6.5 0 1 0 12 18.5 M 12 14.5 A 2.5 2.5 0 1 0 12 9.5 A 2.5 2.5 0 1 0 12 14.5 M 18.5 12 L 21.5 12 M 16.6 16.6 L 18.7 18.7 M 12 18.5 L 12 21.5 M 7.4 16.6 L 5.3 18.7 M 5.5 12 L 2.5 12 M 7.4 7.4 L 5.3 5.3 M 12 5.5 L 12 2.5 M 16.6 7.4 L 18.7 5.3")
    val muted = symbol("M 6 17 L 6 11 A 6 6 0 0 1 18 11 L 18 17 L 20 19 L 4 19 Z M 10 22 L 14 22 M 3 3 L 21 21")
    val bell = symbol("M 6 17 L 6 11 A 6 6 0 0 1 18 11 L 18 17 L 20 19 L 4 19 Z M 10 22 L 14 22")
    val lock = symbol("M 5 11 L 19 11 L 19 21 L 5 21 Z M 8 11 L 8 8 A 4 4 0 0 1 16 8 L 16 11 M 12 14.5 L 12 17.5")
    val backup = symbol("M 5 4.5 L 5 9.5 L 10 9.5 M 5 9.5 A 7.5 7.5 0 1 1 4.5 13.5 M 12 8 L 12 12.5 L 15 14.5")
    val download = symbol("M 12 4 L 12 15 M 7.5 10.5 L 12 15 L 16.5 10.5 M 5 20 L 19 20")
    val about = symbol("M 12 21 A 9 9 0 1 0 12 3 A 9 9 0 1 0 12 21 M 12 11 L 12 17 M 12 7 L 12 9")
    val logOut = symbol("M 13 4 L 5 4 L 5 20 L 13 20 M 10 12 L 20 12 M 16 8 L 20 12 L 16 16")
    val forward = symbol("M 9 5.5 L 15.5 12 L 9 18.5")
    val search = symbol("M 10.5 17 A 6.5 6.5 0 1 0 10.5 4 A 6.5 6.5 0 1 0 10.5 17 M 15.5 15.5 L 20.5 20.5")
    val call = symbol("M 6 3.5 L 9.5 3.5 L 11 8.5 L 8.5 10 A 12 12 0 0 0 14 15.5 L 15.5 13 L 20.5 14.5 L 20.5 18 A 2.5 2.5 0 0 1 18 20.5 A 14.5 14.5 0 0 1 3.5 6 A 2.5 2.5 0 0 1 6 3.5 Z")
    val microphone = symbol("M 9 6 A 3 3 0 0 1 15 6 L 15 11 A 3 3 0 0 1 9 11 Z M 5.5 11 A 6.5 6.5 0 0 0 18.5 11 M 12 17.5 L 12 21")
    val microphoneOff = symbol("M 9 6 A 3 3 0 0 1 15 6 L 15 11 A 3 3 0 0 1 9 11 Z M 5.5 11 A 6.5 6.5 0 0 0 18.5 11 M 12 17.5 L 12 21 M 3 3 L 21 21")
    val loudspeaker = symbol("M 4 9.5 L 7.5 9.5 L 12 5 L 12 19 L 7.5 14.5 L 4 14.5 Z M 15 9 A 4 4 0 0 1 15 15 M 17.5 6 A 8.5 8.5 0 0 1 17.5 18")
    val send = symbol("M 3.5 11 L 20.5 3.5 L 13 20.5 L 10.5 13.5 Z M 10.5 13.5 L 20.5 3.5")
    val back = symbol("M 20 12 L 5 12 M 11 6 L 5 12 L 11 18")

    fun symbol(path: String) = ImageVector.Builder(
        defaultWidth = 24.dp, defaultHeight = 24.dp, viewportWidth = 24f, viewportHeight = 24f,
    ).addPath(addPathNodes(path), stroke = SolidColor(Color.Black), strokeLineWidth = 2f).build()
}

/** Keeps clear of the status bar and cutouts. The bottom is left to each screen, for its list or keyboard. */
@Composable
fun Modifier.screenPadding() =
    windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal))

/** The top of every screen but the tabs and the sign-in. */
@Composable
fun TitleBar(title: String, onBack: () -> Unit) {
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
        BackButton(onBack)
        Title(title, Modifier.weight(1f))
    }
}

@Composable
fun Title(text: String, modifier: Modifier = Modifier) {
    Text(
        text,
        modifier.semantics { heading() },
        fontSize = 22.sp,
        lineHeight = 28.sp,
        fontWeight = FontWeight.SemiBold,
        maxLines = 1,
        overflow = TextOverflow.Ellipsis,
    )
}

@Composable
fun BackButton(onBack: () -> Unit) {
    IconButton(onBack, Modifier.size(48.dp)) { Icon(Symbols.back, stringResource(R.string.back)) }
}

/** For a text box without a line around it; it needs a round shape. */
@Composable
fun filledFieldColors(): TextFieldColors {
    val box = MaterialTheme.colorScheme.surfaceContainer
    return TextFieldDefaults.colors(
        focusedContainerColor = box,
        unfocusedContainerColor = box,
        focusedIndicatorColor = Color.Transparent,
        unfocusedIndicatorColor = Color.Transparent,
    )
}

/** The core's latest message, red when it is an error. */
@Composable
fun StatusText(state: AppState, modifier: Modifier = Modifier) {
    val colors = MaterialTheme.colorScheme
    Text(state.status, modifier, color = if (state.statusIsError) colors.error else colors.onSurfaceVariant)
}

/** A full-width button whose text wraps. `primary` is the one the user most likely wants. */
@Composable
fun WideButton(text: String, onClick: () -> Unit, primary: Boolean = false, enabled: Boolean = true) {
    val modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp)
    val content: @Composable () -> Unit = { Text(text, fontSize = 16.sp, textAlign = TextAlign.Center) }
    if (primary) {
        Button(onClick, modifier, enabled) { content() }
    } else {
        OutlinedButton(onClick, modifier, enabled) { content() }
    }
}

/** The picture, the symbol, or else the first letter of the name. Decoration: the name beside it says the same. */
@Composable
fun Avatar(name: String, symbol: ImageVector? = null, picture: ImageBitmap? = null, size: Dp = 40.dp) {
    val bg = when {
        picture != null -> MaterialTheme.colorScheme.outlineVariant
        symbol == Symbols.myCloud -> Color(0xFF3390EC)
        else -> telegramAvatarColor(name)
    }
    Box(
        Modifier.size(size).clip(CircleShape).background(bg),
        contentAlignment = Alignment.Center,
    ) {
        val trimmed = name.trim()
        if (picture != null) {
            Image(picture, contentDescription = null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
        } else if (symbol != null || trimmed.isEmpty() || trimmed == UNKNOWN_CONTACT) {
            Icon(symbol ?: Symbols.person, contentDescription = null, Modifier.size(size * 0.56f), tint = Color.White)
        } else {
            // The circle does not grow with the phone's text size, so the letter must not either.
            val letter = with(LocalDensity.current) { (size * 0.44f).toSp() }
            Text(
                trimmed.substring(0, trimmed.offsetByCodePoints(0, 1)).uppercase(),
                color = Color.White,
                fontSize = letter,
                lineHeight = letter,
                fontWeight = FontWeight.SemiBold,
            )
        }
    }
}
