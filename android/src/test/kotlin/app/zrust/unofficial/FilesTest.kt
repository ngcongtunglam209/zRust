package app.zrust.unofficial

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class FilesTest {
    private var accepts = true
    private val calls = mutableListOf<String>()
    private val core = object : Core by FakeCore() {
        override fun download(threadId: Long, id: Long, tsMs: Long) = accepts.also { calls.add("download $id") }
        override fun cancelDownload() {
            calls.add("cancel")
        }
    }
    private val downloads = DownloadState(core)
    private val first = FileKey(1, 5, 1000)
    private val second = FileKey(1, 6, 2000)

    private fun progress(key: FileKey, received: Long) =
        downloads.onEvent(Event.DownloadProgress(key.threadId, key.id, key.tsMs, received, 10))

    private fun done(key: FileKey, path: String?, error: String?) =
        downloads.onEvent(Event.DownloadDone(key.threadId, key.id, key.tsMs, path, path?.let { "a.pdf" }, error))

    @Test
    fun oneDownloadAtATime() {
        downloads.start(first)
        progress(first, 4)
        assertEquals(Download.Running(4, 10), downloads[first])
        downloads.start(second)
        assertEquals(Download.Refused(R.string.one_download), downloads[second])
        assertEquals(listOf("download 5"), calls)
        done(first, null, "No")
        assertEquals(Download.Failed("No"), downloads[first])
        accepts = false
        downloads.start(second)
        assertEquals(Download.Refused(R.string.no_download), downloads[second])
    }

    @Test
    fun aCancelledOneStaysCancelled() {
        downloads.start(first)
        downloads.cancel(first)
        progress(first, 8) // was already on its way
        assertNull(downloads[first])
        assertEquals(listOf("download 5", "cancel"), calls)
        downloads.start(second)
        assertEquals(Download.Running(0, 0), downloads[second])
        downloads.onEvent(Event.SignedOut)
        assertNull(downloads[second])
    }

    @Test
    fun aFileThatAndroidDeletedIsDownloadedAgain() {
        val file = File.createTempFile("zrust", null)
        done(first, file.path, null)
        downloads.askWhere(first)
        assertEquals(Download.Done(file, "a.pdf"), downloads.question)
        file.delete()
        assertNull(downloads.ready(first))
        assertEquals(Download.Refused(R.string.download_gone), downloads[first])
    }

    @Test
    fun aRecalledMessageTakesItsDownloadAlong() {
        val file = File.createTempFile("zrust", null)
        done(first, file.path, null)
        downloads.askWhere(first)
        downloads.start(second)
        fun inbox(files: Set<FileKey>, id: Long = 1) = downloads.onEvent(Event.Inbox(listOf(Conversation(
            id, false, "", "", 0, unread = false, loadsOlder = false, muted = false,
            messages = listOf(first, second).map {
                Message(it.id, it.tsMs, "", "", "", "", false, false, FileInfo("a.pdf", 1, false).takeIf { _ -> it in files })
            },
        ))))
        inbox(setOf(first, second))
        inbox(emptySet(), id = 2) // a load that left the conversation out
        assertEquals(Download.Running(0, 0), downloads[second])
        inbox(setOf(second))
        assertNull(downloads[first])
        assertNull(downloads.question)
        assertFalse(file.exists())
        inbox(emptySet())
        assertNull(downloads[second])
        assertEquals(listOf("download 6", "cancel"), calls)
    }

    @Test
    fun whatCanInstallOrRunIsOnlySaved() {
        for (name in listOf("a.apk", "Ảnh.pdf.APK", "a.b.xapk", ".js", "a.HTML", "a.svg", "a.crt")) assertFalse(name, canOpen(name))
        for (name in listOf("a.pdf", "a.apk.pdf", "apk", "video.mp4", "a.", "a.lạ")) assertTrue(name, canOpen(name))
    }
}
