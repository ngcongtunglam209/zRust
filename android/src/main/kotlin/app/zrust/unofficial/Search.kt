package app.zrust.unofficial

import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.LocalTextStyle
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextFieldDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp
import java.text.Normalizer

private val ACCENTS = Regex("\\p{Mn}+")
private val SPACES = Regex("\\s+")

/** Whether the title has every word of the search, in any order, ignoring case and accents. */
fun titleMatches(title: String, search: String): Boolean {
    val plain = withoutAccents(title)
    return withoutAccents(search).split(SPACES).all { it in plain }
}

/** A search box lower than Material's own, whose height cannot be changed. It still grows with the text size. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SearchField(text: String, hint: String, onChange: (String) -> Unit) {
    val colors = MaterialTheme.colorScheme
    val tg = LocalTelegram.current
    val interaction = remember { MutableInteractionSource() }
    BasicTextField(
        text,
        onChange,
        Modifier.fillMaxWidth().heightIn(min = 38.dp),
        textStyle = LocalTextStyle.current.copy(color = colors.onSurface),
        singleLine = true,
        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
        interactionSource = interaction,
        cursorBrush = SolidColor(colors.primary),
    ) { field ->
        TextFieldDefaults.DecorationBox(
            value = text,
            innerTextField = field,
            enabled = true,
            singleLine = true,
            visualTransformation = VisualTransformation.None,
            interactionSource = interaction,
            placeholder = { Text(hint, color = colors.onSurfaceVariant) },
            leadingIcon = { Icon(Symbols.search, contentDescription = null, tint = colors.onSurfaceVariant) },
            shape = RoundedCornerShape(10.dp),
            colors = TextFieldDefaults.colors(
                focusedContainerColor = tg.searchBg,
                unfocusedContainerColor = tg.searchBg,
                focusedIndicatorColor = androidx.compose.ui.graphics.Color.Transparent,
                unfocusedIndicatorColor = androidx.compose.ui.graphics.Color.Transparent,
            ),
            contentPadding = PaddingValues(vertical = 8.dp),
        )
    }
}

private fun withoutAccents(text: String) =
    Normalizer.normalize(text.lowercase(), Normalizer.Form.NFD).replace(ACCENTS, "").replace('đ', 'd')
