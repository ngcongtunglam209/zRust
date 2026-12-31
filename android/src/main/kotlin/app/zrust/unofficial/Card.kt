package app.zrust.unofficial

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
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
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/** The header opens with a tap on the whole message, and each part below it with a tap of its own. */
@Composable
fun CardParts(parts: List<CardItem>, pictures: PictureState, color: Color, onLink: (String) -> Unit) {
    val header = parts.first()
    if (header.picture.isNotEmpty()) {
        CardPicture(header.picture, pictures, Modifier.fillMaxWidth().aspectRatio(1.55f))
    }
    CardTexts(header, color)
    for (part in parts.drop(1)) {
        HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
        Row(
            Modifier
                .fillMaxWidth()
                .heightIn(min = 48.dp)
                .then(if (part.link.isEmpty()) Modifier else Modifier.clickable(onClickLabel = stringResource(R.string.show_link), role = Role.Button) { onLink(part.link) })
                .padding(vertical = 6.dp),
            Arrangement.spacedBy(8.dp),
            Alignment.CenterVertically,
        ) {
            Box(Modifier.weight(1f)) { CardTexts(part, color) }
            if (part.picture.isNotEmpty()) CardPicture(part.picture, pictures, Modifier.size(48.dp))
        }
    }
}

@Composable
private fun CardTexts(item: CardItem, color: Color) {
    Column {
        if (item.title.isNotEmpty()) Text(item.title, color = color, fontSize = 17.sp, fontWeight = FontWeight.SemiBold)
        if (item.text.isNotEmpty()) Text(item.text, color = color, fontSize = 16.sp)
    }
}

/** Decoration, in a box that has its size from the start, so loading it does not move the messages. */
@Composable
private fun CardPicture(url: String, pictures: PictureState, modifier: Modifier) {
    val image = loaded(pictures, url)
    Box(modifier.clip(RoundedCornerShape(8.dp)).background(MaterialTheme.colorScheme.outlineVariant)) {
        if (image != null) Image(image, contentDescription = null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
    }
}

/** A tap never sends anything: an answer goes to the empty message box, where the user sees it before sending it. */
@Composable
fun CardButtons(buttons: List<CardItem>, chat: ChatState, color: Color, onLink: (String) -> Unit) {
    val draft = chat.draft(chat.open?.id ?: return)
    for (button in buttons) {
        WideButton(
            button.title,
            { if (button.link.isNotEmpty()) onLink(button.link) else draft.setTextAndPlaceCursorAtEnd(button.reply) },
            enabled = button.link.isNotEmpty() || button.reply.isNotEmpty() && draft.text.isEmpty(),
        )
    }
    if (buttons.any { it.link.isEmpty() && it.reply.isEmpty() }) {
        Text(stringResource(R.string.only_in_zalo), color = color, fontSize = 14.sp)
    }
}
