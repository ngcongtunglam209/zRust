package app.zrust.unofficial

import android.content.ActivityNotFoundException
import android.content.ContentResolver
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.DocumentsContract
import android.text.format.Formatter
import android.webkit.MimeTypeMap
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContract
import androidx.activity.result.contract.ActivityResultContracts.CreateDocument
import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.heightIn
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.content.FileProvider
import java.io.File
import java.io.FileNotFoundException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * Opening these can install or run something: apps, scripts, web pages with scripts, and certificates
 * that Android would trust.
 */
private val ONLY_SAVED = setOf(
    "apk", "apks", "xapk", "apkm", "jar", "dex", "sh", "bat", "cmd", "exe", "msi", "js", "vbs", "scr",
    "html", "htm", "xhtml", "xht", "shtml", "mht", "mhtml", "svg", "svgz",
    "cer", "crt", "der", "pem", "p12", "pfx",
)

private fun extension(name: String) = name.substringAfterLast('.', "").lowercase()

fun canOpen(name: String) = extension(name) !in ONLY_SAVED

/** From the name only: what the sender or a server calls the type is not asked. */
private fun mimeType(name: String) =
    MimeTypeMap.getSingleton().getMimeTypeFromExtension(extension(name)) ?: "application/octet-stream"

/** Which message a file belongs to. */
data class FileKey(val threadId: Long, val id: Long, val tsMs: Long)

sealed interface Download {
    data class Running(val received: Long, val total: Long) : Download

    /** `error` is the core's. */
    data class Failed(val error: String) : Download
    data class Refused(@StringRes val why: Int) : Download

    /** `note` is how saving ended. The core deletes the file when zrust starts or the user signs out. */
    data class Done(val file: File, val name: String, @StringRes val note: Int? = null) : Download
}

/** Files and videos from other people. Nothing is fetched or opened before the user taps a button. */
class DownloadState(private val core: Core) {
    private val held = mutableStateMapOf<FileKey, Download>()
    private val scope = CoroutineScope(Dispatchers.Main)

    /** What to ask a place for. The screen asks and sets this to null. */
    var question by mutableStateOf<Download.Done?>(null)
    private var saving: FileKey? = null

    operator fun get(key: FileKey) = held[key]

    fun start(key: FileKey) {
        held[key] = when {
            held.values.any { it is Download.Running } -> Download.Refused(R.string.one_download)
            core.download(key.threadId, key.id, key.tsMs) -> Download.Running(0, 0)
            else -> Download.Refused(R.string.no_download)
        }
    }

    /** No event follows, so this resets the row itself. */
    fun cancel(key: FileKey) {
        core.cancelDownload()
        held.remove(key)
    }

    /** Null if Android has deleted the file, which it may do with anything in a cache. */
    fun ready(key: FileKey): Download.Done? {
        val done = held[key] as? Download.Done ?: return null
        if (done.file.exists()) return done
        held[key] = Download.Refused(R.string.download_gone)
        return null
    }

    fun askWhere(key: FileKey) {
        question = ready(key) ?: return
        saving = key
    }

    /** `to` is a new document of the user's, or null if they changed their mind. */
    fun save(resolver: ContentResolver, to: Uri?) {
        val key = saving ?: return
        saving = null
        val done = held[key] as? Download.Done ?: return
        if (to == null) return
        scope.launch {
            val saved = withContext(Dispatchers.IO) { copy(resolver, done.file, to) }
            noteSaved(key, saved)
        }
    }

    fun cannotAsk() {
        saving?.let { noteSaved(it, false) }
        saving = null
    }

    private fun noteSaved(key: FileKey, saved: Boolean) {
        val done = held[key] as? Download.Done ?: return // signed out meanwhile
        held[key] = done.copy(note = if (saved) R.string.saved else R.string.save_failed)
    }

    /** A message that was recalled or deleted has no file any more, so its download must not stay either. */
    private fun forgetRecalled(conversations: List<Conversation>) {
        for (key in held.keys.toList()) {
            val messages = conversations.find { it.id == key.threadId }?.messages ?: continue
            if (messages.any { it.id == key.id && it.tsMs == key.tsMs && it.file != null }) continue
            when (val download = held.remove(key)) {
                is Download.Running -> core.cancelDownload()
                is Download.Done -> download.file.delete()
                else -> {}
            }
            if (saving == key) {
                question = null
                saving = null
            }
        }
    }

    fun onEvent(event: Event) {
        when (event) {
            is Event.DownloadProgress -> {
                val key = FileKey(event.threadId, event.id, event.tsMs)
                // One can still arrive after a cancel.
                if (held[key] is Download.Running) held[key] = Download.Running(event.received, event.total)
            }
            is Event.DownloadDone -> held[FileKey(event.threadId, event.id, event.tsMs)] =
                if (event.path != null && event.name != null) {
                    Download.Done(File(event.path), event.name)
                } else {
                    Download.Failed(event.error.orEmpty())
                }
            is Event.Inbox -> forgetRecalled(event.conversations)
            Event.SignedOut -> {
                held.clear()
                question = null
                saving = null
            }
            else -> {}
        }
    }
}

/** Never log why it failed: that can quote the file's name. */
private fun copy(resolver: ContentResolver, from: File, to: Uri): Boolean = try {
    from.inputStream().use { input ->
        val output = resolver.openOutputStream(to, "wt") ?: throw FileNotFoundException()
        try {
            output.use { input.copyTo(it) }
        } catch (e: Exception) {
            DocumentsContract.deleteDocument(resolver, to) // half a file would look like the whole one
            throw e
        }
    }
    true
} catch (_: Exception) {
    false
}

/** Lets one app that the user chooses read one downloaded file. */
class DownloadProvider : FileProvider() {
    /** The file itself has no extension. */
    override fun getType(uri: Uri) = mimeType(uri.getQueryParameter("displayName").orEmpty())
}

private fun openWith(context: Context, done: Download.Done): Intent {
    val uri = FileProvider.getUriForFile(context, "${context.packageName}.downloads", done.file, done.name)
    val view = Intent(Intent.ACTION_VIEW)
        .setDataAndType(uri, mimeType(done.name))
        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    return Intent.createChooser(view, null)
}

private object SaveAs : ActivityResultContract<Download.Done, Uri?>() {
    override fun createIntent(context: Context, input: Download.Done) =
        CreateDocument(mimeType(input.name)).createIntent(context, input.name)

    override fun parseResult(resultCode: Int, intent: Intent?) = CreateDocument("*/*").parseResult(resultCode, intent)
}

/** Asks where to save. It is not in the row, because one that leaves the screen would miss the answer. */
@Composable
fun SaveQuestion(downloads: DownloadState) {
    val resolver = LocalContext.current.contentResolver
    val picker = rememberLauncherForActivityResult(SaveAs) { downloads.save(resolver, it) }
    LaunchedEffect(downloads.question) {
        val question = downloads.question ?: return@LaunchedEffect
        try {
            picker.launch(question)
        } catch (_: ActivityNotFoundException) {
            downloads.cannotAsk()
        }
        downloads.question = null
    }
}

/** The file or video in a message, and what can be done with it. */
@Composable
fun FileRow(message: Message, file: FileInfo, state: AppState) {
    val downloads = state.downloads
    val key = FileKey(state.chat.open?.id ?: return, message.id, message.tsMs)
    val context = LocalContext.current
    val colors = MaterialTheme.colorScheme
    val name = if (file.video) stringResource(R.string.video) else file.name
    val size = if (file.size > 0) Formatter.formatShortFileSize(context, file.size) else ""
    val quiet = if (message.fromMe) colors.onSecondaryContainer else colors.onSurfaceVariant
    val kind = if (file.video) "" else stringResource(R.string.file)
    val spoken = spoken(message, listOf(kind, name, size).filter(String::isNotEmpty).joinToString())
    Row(
        Modifier.clearAndSetSemantics { contentDescription = spoken },
        Arrangement.spacedBy(8.dp),
        Alignment.CenterVertically,
    ) {
        Icon(if (file.video) Symbols.video else Symbols.file, contentDescription = null)
        Column {
            Text(name, fontSize = 17.sp) // all of it, because the end tells what it is
            if (size.isNotEmpty()) Text(size, color = quiet, fontSize = 14.sp)
        }
    }
    when (val download = downloads[key]) {
        is Download.Running -> {
            val start = stringResource(R.string.downloading_start)
            Text(
                when {
                    download.total > 0 ->
                        stringResource(R.string.downloading, (download.received * 100 / download.total).coerceAtMost(100).toInt())
                    download.received > 0 -> "$start ${Formatter.formatShortFileSize(context, download.received)}"
                    else -> start
                },
                color = quiet,
                fontSize = 14.sp,
            )
            FileAction(R.string.cancel, stringResource(R.string.cancel_download, name)) { downloads.cancel(key) }
        }
        is Download.Done -> {
            val opens = canOpen(download.name)
            if (!opens) Note(stringResource(R.string.only_saved), quiet)
            else if (download.note != R.string.saved) Note(stringResource(R.string.downloaded), quiet)
            download.note?.let { Note(stringResource(it), if (it == R.string.saved) quiet else colors.error) }
            FlowRow {
                if (opens) {
                    FileAction(R.string.open, stringResource(R.string.open_name, name)) {
                        downloads.ready(key)?.let { context.startActivity(openWith(context, it)) }
                    }
                }
                FileAction(R.string.save, stringResource(R.string.save_name, name)) { downloads.askWhere(key) }
            }
        }
        else -> {
            if (download is Download.Failed) Note(download.error, colors.error)
            if (download is Download.Refused) Note(stringResource(download.why), colors.error)
            FileAction(R.string.download, stringResource(R.string.download_name, name)) { downloads.start(key) }
        }
    }
}

@Composable
private fun Note(text: String, color: Color) {
    Text(text, Modifier.semantics { liveRegion = LiveRegionMode.Polite }, color = color, fontSize = 14.sp)
}

/** `spoken` also names the file, because TalkBack can reach the button without passing the name. */
@Composable
private fun FileAction(@StringRes text: Int, spoken: String, onClick: () -> Unit) {
    TextButton(onClick, Modifier.heightIn(min = 48.dp).semantics { contentDescription = spoken }) {
        Text(stringResource(text), Modifier.clearAndSetSemantics {}, fontSize = 16.sp)
    }
}
