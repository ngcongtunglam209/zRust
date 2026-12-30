package app.zrust.unofficial

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.Image
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.itemsIndexed
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp

/** The pack inside Zalo's own app; the core knows its stickers without asking. */
private const val BUILT_IN = 0

/** The user's sticker packs, asked for when the list is first opened. */
class StickerState(private val core: Core) {
    var open by mutableStateOf(false)
        private set

    /** Null until they are here. */
    var packs by mutableStateOf<Event.StickerPacks?>(null)
        private set
    var chosen by mutableStateOf<Int?>(null)
        private set
    private val loaded = mutableStateMapOf<Int, Event.StickerPack>()
    private var loadingList = false
    private val loading = HashSet<Int>()

    /** Null while it loads. */
    operator fun get(pack: Int) = loaded[pack]

    fun toggle() {
        open = !open
        if (open && packs == null) load()
    }

    fun close() {
        open = false
    }

    fun load() {
        if (loadingList) return
        loadingList = true
        packs = null
        core.loadStickerPacks()
    }

    /** Asks for the pack unless it is here already. Only the chosen one, to keep the requests to Zalo few. */
    fun choose(pack: Int) {
        chosen = pack
        if (pack in loading || loaded[pack]?.error == null && pack in loaded) return
        if (core.loadStickerPack(pack)) {
            loaded.remove(pack)
            loading += pack
        }
    }

    fun onEvent(event: Event) {
        when (event) {
            is Event.StickerPacks -> if (loadingList) {
                loadingList = false
                packs = event
                val first = chosen?.takeIf { it in event.packs } ?: event.packs.firstOrNull()
                if (first != null) choose(first)
            }
            is Event.StickerPack -> if (loading.remove(event.pack)) loaded[event.pack] = event
            Event.SignedOut -> {
                open = false
                packs = null
                chosen = null
                loadingList = false
                loading.clear()
                loaded.clear()
            }
            else -> {}
        }
    }
}

@Composable
fun StickerPanel(state: AppState) {
    val stickers = state.stickers
    BackHandler(onBack = stickers::close)
    Column(Modifier.fillMaxWidth().fillMaxHeight(0.45f), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        val packs = stickers.packs
        if (packs == null) {
            Note(stringResource(R.string.loading_stickers))
            return@Column
        }
        if (packs.error != null) Failure(packs.error, stickers::load)
        if (packs.packs.size > 1) {
            LazyRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                itemsIndexed(packs.packs, key = { _, pack -> pack }) { index, pack ->
                    val name = stickers[pack]?.name.orEmpty()
                    FilterChip(pack == stickers.chosen, { stickers.choose(pack) }, {
                        Text(
                            when {
                                pack == BUILT_IN -> stringResource(R.string.built_in_stickers)
                                name.isNotEmpty() -> name
                                else -> stringResource(R.string.sticker_pack, index + 1)
                            },
                            maxLines = 1,
                        )
                    })
                }
            }
        }
        val chosen = stickers.chosen
        val pack = chosen?.let { stickers[it] }
        when {
            chosen == null -> Note(stringResource(R.string.no_stickers))
            pack == null -> Note(stringResource(R.string.loading_stickers))
            pack.error != null -> Failure(pack.error) { stickers.choose(chosen) }
            pack.stickers.isEmpty() -> Note(stringResource(R.string.no_stickers))
            else -> key(chosen) { StickerGrid(state, pack.stickers) } // another pack starts at its top
        }
    }
}

@Composable
private fun StickerGrid(state: AppState, stickers: List<Sticker>) {
    LazyVerticalGrid(
        GridCells.Adaptive(72.dp),
        Modifier.fillMaxSize(),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        itemsIndexed(stickers) { index, sticker ->
            val picture = state.pictures[sticker.picture]
            LaunchedEffect(sticker.picture, picture == null) { state.pictures.show(sticker.picture) }
            val label = stringResource(R.string.sticker_number, index + 1)
            Box(
                Modifier
                    .size(72.dp)
                    .clickable(!state.chat.sending, stringResource(R.string.send), Role.Button) {
                        if (state.chat.send(sticker)) state.stickers.close()
                    }
                    .semantics { contentDescription = label },
                contentAlignment = Alignment.Center,
            ) {
                if (picture is Picture.Loaded) {
                    Image(picture.image, contentDescription = null, Modifier.fillMaxSize().padding(4.dp))
                } else {
                    Text(if (picture == Picture.Failed) "?" else "…", color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
        }
    }
}

@Composable
private fun Note(text: String) {
    Text(text, Modifier.padding(8.dp), color = MaterialTheme.colorScheme.onSurfaceVariant)
}

@Composable
private fun Failure(error: String, onRetry: () -> Unit) {
    Text(error, color = MaterialTheme.colorScheme.error)
    WideButton(stringResource(R.string.load_again), onRetry)
}
