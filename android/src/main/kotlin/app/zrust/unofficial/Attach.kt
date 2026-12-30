package app.zrust.unofficial

import android.content.ActivityNotFoundException
import android.content.Context
import android.graphics.Bitmap
import android.graphics.ImageDecoder
import android.media.MediaMetadataRetriever
import android.net.Uri
import android.os.Build
import android.provider.OpenableColumns
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts.OpenDocument
import androidx.activity.result.contract.ActivityResultContracts.PickVisualMedia
import androidx.annotation.RequiresApi
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import java.io.File
import java.io.FileNotFoundException
import kotlin.coroutines.cancellation.CancellationException
import kotlin.math.max
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext

/** The core refuses more, so nothing beyond one byte over it is copied. */
private const val MAX_BYTES = 100L shl 20

/** The core sends photos at this size at most. */
private const val PHOTO_SIDE = 2048

/** What the user picked, as a copy that the core can read by its path. */
sealed interface Picked {
    val file: File

    /** Without a `preview` before Android 9. */
    class Photo(override val file: File, val preview: ImageBitmap?) : Picked
    class Video(override val file: File, val poster: File, val preview: ImageBitmap, val durationMs: Long) : Picked
    class Document(override val file: File, val name: String) : Picked
}

/** A photo, video or file on its way from another app to the open conversation. */
class AttachState {
    /** What is being copied, and whether to send it as a file whatever it is. */
    var reading by mutableStateOf<Pair<Uri, Boolean>?>(null)
        private set

    /** Shown to the user, who has not agreed to send it yet. */
    var picked by mutableStateOf<Picked?>(null)
        private set
    var failed by mutableStateOf(false)
        private set
    private var sending: Picked? = null

    fun read(uri: Uri, asFile: Boolean) {
        cancel()
        reading = uri to asFile
    }

    fun finish(result: Picked?) {
        reading = null
        picked = result
        failed = result == null
    }

    /** Call when the core took it. The copy stays until the core is done with it. */
    fun sent() {
        sending = picked
        picked = null
    }

    fun cancel() {
        delete(picked)
        reading = null
        picked = null
        failed = false
    }

    fun onEvent(event: Event) {
        if (event is Event.SendDone || event == Event.SignedOut) {
            delete(sending)
            sending = null
        }
        if (event == Event.SignedOut) cancel()
    }

    private fun delete(picked: Picked?) {
        picked?.file?.delete()
        (picked as? Picked.Video)?.poster?.delete()
    }
}

/** Copies of what the user picked. Nothing in it is needed after a restart. */
fun attachFolder(context: Context) = File(context.cacheDir, "attach")

/** Null if it cannot be read. Never log why: it can quote the file's name. */
suspend fun readPicked(context: Context, uri: Uri, asFile: Boolean): Picked? = withContext(Dispatchers.IO) {
    attachFolder(context).mkdirs()
    val file = File.createTempFile("picked", null, attachFolder(context))
    var result: Picked? = null
    try {
        val type = context.contentResolver.getType(uri).orEmpty()
        result = when {
            asFile || !(type.startsWith("image/") || type.startsWith("video/")) -> {
                copy(context, uri, file)
                Picked.Document(file, nameOf(context, uri))
            }
            type.startsWith("video/") -> {
                copy(context, uri, file)
                readVideo(file)
            }
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.P -> readPhoto(context, uri, file)
            else -> {
                copy(context, uri, file)
                Picked.Photo(file, null)
            }
        }
    } catch (e: CancellationException) {
        throw e
    } catch (_: Exception) {
        // `result` stays null.
    } finally {
        if (result == null) file.delete()
    }
    result
}

private suspend fun copy(context: Context, uri: Uri, to: File) {
    val source = context.contentResolver.openInputStream(uri) ?: throw FileNotFoundException()
    source.use { input ->
        to.outputStream().use { output ->
            val block = ByteArray(64 shl 10)
            var copied = 0L
            while (copied <= MAX_BYTES) {
                currentCoroutineContext().ensureActive()
                val count = input.read(block)
                if (count < 0) break
                output.write(block, 0, count)
                copied += count
            }
        }
    }
}

private fun nameOf(context: Context, uri: Uri): String {
    val name = context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
        ?.use { if (it.moveToFirst()) it.getString(0) else null }
    return name?.trim().orEmpty().ifEmpty { "file" }
}

/** Android reads HEIC and WebP, which the core cannot, and huge photos in less memory. The core makes the JPEG to send. */
@RequiresApi(Build.VERSION_CODES.P)
private fun readPhoto(context: Context, uri: Uri, file: File): Picked {
    val photo = ImageDecoder.decodeBitmap(ImageDecoder.createSource(context.contentResolver, uri)) { decoder, info, _ ->
        decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
        val side = max(info.size.width, info.size.height)
        if (side > PHOTO_SIDE) {
            fun scaled(length: Int) = (length.toLong() * PHOTO_SIDE / side).toInt().coerceAtLeast(1)
            decoder.setTargetSize(scaled(info.size.width), scaled(info.size.height))
        }
    }
    // A JPEG would turn what is see-through black.
    save(photo, if (photo.hasAlpha()) Bitmap.CompressFormat.PNG else Bitmap.CompressFormat.JPEG, file)
    return Picked.Photo(file, photo.asImageBitmap())
}

private fun readVideo(file: File): Picked? {
    val video = MediaMetadataRetriever()
    try {
        video.setDataSource(file.path)
        // Upright, as the user sees the video, so its size is the one to send.
        val frame = video.frameAtTime ?: return null
        val duration = video.extractMetadata(MediaMetadataRetriever.METADATA_KEY_DURATION)?.toLongOrNull() ?: return null
        val poster = File(file.path + ".poster")
        save(frame, Bitmap.CompressFormat.JPEG, poster)
        return Picked.Video(file, poster, frame.asImageBitmap(), duration)
    } finally {
        video.release()
    }
}

private fun save(picture: Bitmap, format: Bitmap.CompressFormat, file: File) {
    file.outputStream().use { check(picture.compress(format, 95, it)) }
}

/** The button that opens Android's own pickers, so zrust needs no permission to see the user's files. */
@Composable
fun AttachButton(attach: AttachState, onOpen: () -> Unit) {
    var menu by remember { mutableStateOf(false) }
    val media = rememberLauncherForActivityResult(PickVisualMedia()) { if (it != null) attach.read(it, asFile = false) }
    val files = rememberLauncherForActivityResult(OpenDocument()) { if (it != null) attach.read(it, asFile = true) }
    fun pick(launch: () -> Unit) {
        menu = false
        try {
            launch()
        } catch (_: ActivityNotFoundException) {
            attach.finish(null)
        }
    }
    Box {
        IconButton({
            onOpen()
            menu = true
        }, enabled = attach.reading == null) { Icon(Symbols.attach, stringResource(R.string.attach)) }
        DropdownMenu(menu, { menu = false }) {
            DropdownMenuItem(
                { Text(stringResource(R.string.photo_or_video)) },
                { pick { media.launch(PickVisualMediaRequest(PickVisualMedia.ImageAndVideo)) } },
            )
            DropdownMenuItem({ Text(stringResource(R.string.file)) }, { pick { files.launch(arrayOf("*/*")) } })
        }
    }
}

/** Copies what was picked, then asks before anything leaves the phone. */
@Composable
fun Attachment(state: AppState, thread: Conversation) {
    val attach = state.attach
    val context = LocalContext.current
    attach.reading?.let { (uri, asFile) ->
        LaunchedEffect(uri, asFile) { attach.finish(readPicked(context, uri, asFile)) }
        Text(stringResource(R.string.preparing), color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
    if (attach.failed) Text(stringResource(R.string.unreadable), color = MaterialTheme.colorScheme.error)
    val picked = attach.picked ?: return
    AlertDialog(
        onDismissRequest = attach::cancel,
        title = { Text(stringResource(R.string.send_to, thread.title)) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), Arrangement.spacedBy(12.dp)) {
                val preview = when (picked) {
                    is Picked.Photo -> picked.preview
                    is Picked.Video -> picked.preview
                    is Picked.Document -> null
                }
                if (preview != null) {
                    val label = stringResource(if (picked is Picked.Video) R.string.video else R.string.photo)
                    Image(preview, label, Modifier.fillMaxWidth().heightIn(max = 280.dp))
                }
                when (picked) {
                    is Picked.Photo -> if (preview == null) Text(stringResource(R.string.photo))
                    is Picked.Video -> Text(stringResource(R.string.video_note))
                    is Picked.Document -> {
                        Text(picked.name, color = MaterialTheme.colorScheme.onSurface)
                        Text(stringResource(R.string.file_note))
                    }
                }
            }
        },
        confirmButton = {
            TextButton({ if (state.chat.send(picked)) attach.sent() }, enabled = !state.chat.sending) {
                Text(stringResource(R.string.send))
            }
        },
        dismissButton = { TextButton(attach::cancel) { Text(stringResource(R.string.cancel)) } },
    )
}
