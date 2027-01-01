package app.zrust.unofficial

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/** Telegram-style rich OA / Link card: banner image, left accent bar, and clickable sub-items. */
@Composable
fun CardParts(parts: List<CardItem>, pictures: PictureState, color: Color, onLink: (String) -> Unit) {
    val colors = MaterialTheme.colorScheme
    val header = parts.first()
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        if (header.picture.isNotEmpty()) {
            CardPicture(header.picture, pictures, Modifier.fillMaxWidth().aspectRatio(1.65f))
        }
        if (header.title.isNotEmpty() || header.text.isNotEmpty()) {
            Row(Modifier.height(IntrinsicSize.Min), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Box(Modifier.width(3.dp).fillMaxHeight().background(colors.primary, RoundedCornerShape(2.dp)))
                CardTexts(header, color)
            }
        }
        for (part in parts.drop(1)) {
            HorizontalDivider(thickness = 0.5.dp, color = colors.outlineVariant)
            Row(
                Modifier
                    .fillMaxWidth()
                    .heightIn(min = 48.dp)
                    .then(
                        if (part.link.isEmpty()) Modifier
                        else Modifier.clickable(onClickLabel = stringResource(R.string.show_link), role = Role.Button) { onLink(part.link) },
                    )
                    .padding(vertical = 4.dp),
                Arrangement.spacedBy(10.dp),
                Alignment.CenterVertically,
            ) {
                Box(Modifier.weight(1f)) { CardTexts(part, color) }
                if (part.picture.isNotEmpty()) CardPicture(part.picture, pictures, Modifier.size(52.dp))
            }
        }
    }
}

@Composable
private fun CardTexts(item: CardItem, color: Color) {
    Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
        if (item.title.isNotEmpty()) {
            Text(item.title, color = color, fontSize = 15.sp, lineHeight = 20.sp, fontWeight = FontWeight.SemiBold)
        }
        if (item.text.isNotEmpty()) {
            Text(item.text, color = color.copy(alpha = 0.85f), fontSize = 14.sp, lineHeight = 19.sp)
        }
    }
}

/** Decoration, in a box that has its size from the start, so loading it does not move the messages. */
@Composable
private fun CardPicture(url: String, pictures: PictureState, modifier: Modifier) {
    val image = loaded(pictures, url)
    Box(modifier.clip(RoundedCornerShape(10.dp)).background(MaterialTheme.colorScheme.outlineVariant)) {
        if (image != null) Image(image, contentDescription = null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
    }
}

/** Telegram-style inline OA/Card buttons. A tap puts reply text into the draft without auto-sending. */
@Composable
fun CardButtons(buttons: List<CardItem>, chat: ChatState, color: Color, onLink: (String) -> Unit) {
    val draft = chat.draft(chat.open?.id ?: return)
    val colors = MaterialTheme.colorScheme
    Column(Modifier.padding(top = 4.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        for (button in buttons) {
            val enabled = button.link.isNotEmpty() || button.reply.isNotEmpty() && draft.text.isEmpty()
            Box(
                Modifier
                    .fillMaxWidth()
                    .heightIn(min = 40.dp)
                    .clip(RoundedCornerShape(10.dp))
                    .background(colors.primary.copy(alpha = if (enabled) 0.14f else 0.06f))
                    .clickable(enabled = enabled, role = Role.Button) {
                        if (button.link.isNotEmpty()) onLink(button.link) else draft.setTextAndPlaceCursorAtEnd(button.reply)
                    }
                    .padding(horizontal = 12.dp, vertical = 8.dp),
                contentAlignment = Alignment.Center,
            ) {
                Text(
                    button.title,
                    color = if (enabled) colors.primary else color.copy(alpha = 0.45f),
                    fontSize = 14.sp,
                    fontWeight = FontWeight.SemiBold,
                    textAlign = TextAlign.Center,
                )
            }
        }
        if (buttons.any { it.link.isEmpty() && it.reply.isEmpty() }) {
            Text(stringResource(R.string.only_in_zalo), color = color.copy(alpha = 0.7f), fontSize = 13.sp)
        }
    }
}
