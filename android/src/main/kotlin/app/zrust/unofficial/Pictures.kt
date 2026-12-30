package app.zrust.unofficial

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.ImageBitmap

// Longest side in pixels. It also tells the answers of the core apart.
private const val PICTURE_SIZE = 640
private const val PHOTO_SIZE = 2048

/** Pictures kept in memory; about 50 MB of photos at most. */
private const val HELD_PICTURES = 40

sealed interface Picture {
    data object Loading : Picture
    data object Failed : Picture
    class Loaded(val image: ImageBitmap) : Picture
}

/** The photo shown on the whole screen; `image` is null until something has loaded. */
class Photo(val url: String, val image: ImageBitmap?)

/** The pictures in conversations. The core gives addresses only on Zalo's hosts. */
// shortcut: kept in memory only, save them as files if loading them again uses too much data.
class PictureState(private val core: Core) {
    private val held = mutableStateMapOf<String, Picture>()

    /** The addresses in `held`, the one shown longest ago first. */
    private val order = ArrayDeque<String>()

    var photo by mutableStateOf<Photo?>(null)
        private set

    operator fun get(url: String) = held[url]

    /** Call when a picture comes on screen. */
    fun show(url: String) {
        order.remove(url)
        order.addLast(url)
        if (url in held) return
        if (order.size > HELD_PICTURES) held.remove(order.removeFirst())
        held[url] = Picture.Loading
        core.loadPicture(url, PICTURE_SIZE)
    }

    /** Forgets the failed pictures, so that those on screen are asked for again. */
    fun retry() {
        val failed = held.filterValues { it == Picture.Failed }.keys
        order.removeAll(failed)
        failed.forEach(held::remove)
    }

    /** Shows the picture at once in the size held, and then sharper. */
    fun openPhoto(url: String) {
        photo = Photo(url, (held[url] as? Picture.Loaded)?.image)
        core.loadPicture(url, PHOTO_SIZE)
    }

    fun closePhoto() {
        photo = null // frees the large picture
    }

    fun onEvent(event: Event) {
        when (event) {
            is Event.Picture -> when (event.maxSize) {
                PICTURE_SIZE -> if (event.url in held) {
                    held[event.url] = event.picture?.let { Picture.Loaded(it.toImage()) } ?: Picture.Failed
                }
                PHOTO_SIZE -> if (event.url == photo?.url && event.picture != null) {
                    photo = Photo(event.url, event.picture.toImage())
                }
            }
            Event.Connected -> retry()
            Event.SignedOut -> {
                held.clear()
                order.clear()
                photo = null
            }
            else -> {}
        }
    }
}
