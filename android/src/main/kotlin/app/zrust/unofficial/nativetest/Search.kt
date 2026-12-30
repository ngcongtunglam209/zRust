package app.zrust.unofficial.nativetest

import java.text.Normalizer

private val ACCENTS = Regex("\\p{Mn}+")
private val SPACES = Regex("\\s+")

/** Whether the title has every word of the search, in any order, ignoring case and accents. Same as `mobile::title_matches`. */
fun titleMatches(title: String, search: String): Boolean {
    val plain = withoutAccents(title)
    return withoutAccents(search).split(SPACES).all { it in plain }
}

private fun withoutAccents(text: String) =
    Normalizer.normalize(text.lowercase(), Normalizer.Form.NFD).replace(ACCENTS, "").replace('đ', 'd')
