package app.zrust.unofficial

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.content.pm.PackageInstaller.SessionParams
import android.os.Build
import android.provider.Settings
import androidx.annotation.StringRes
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.core.content.IntentCompat
import androidx.core.net.toUri
import java.io.FileNotFoundException
import java.io.IOException
import java.io.InputStream
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject

const val LATEST_RELEASE = "https://api.github.com/repos/teetan003/zrust-theme-telegram/releases/latest"
private const val APK = "zrust.apk"

class Release(val version: String, val notes: String, val url: String, val size: Long, val sha256: String)

/** Reads GitHub's answer about a release. Throws if it is not one that the workflow made. */
fun readRelease(json: String): Release {
    val release = JSONObject(json)
    val version = release.getString("tag_name").removePrefix("v")
    requireNotNull(versionCode(version))
    val assets = release.getJSONArray("assets")
    val apk = (0 until assets.length()).map(assets::getJSONObject).first { it.getString("name") == APK }
    return Release(
        version,
        if (release.isNull("body")) "" else release.getString("body").trim(),
        apk.getString("browser_download_url"),
        apk.getLong("size"),
        apk.getString("digest").removePrefix("sha256:"),
    )
}

/** Android's number for a version such as `0.1.0`, as in `build.gradle.kts`, or null if it is no version. */
fun versionCode(version: String): Int? {
    val parts = version.split('.').map { it.toIntOrNull()?.takeIf { part -> part in 0..255 } ?: return null }
    return if (parts.size == 3) parts.fold(1) { code, part -> code * 256 + part } else null
}

fun isNewer(version: String, installed: String) = (versionCode(version) ?: 0) > (versionCode(installed) ?: 0)

/** GitHub, and the host that it sends downloads to. */
fun isGitHub(url: URL) = url.protocol == "https" && url.port == -1 && url.userInfo == null &&
    url.host in setOf("api.github.com", "github.com", "release-assets.githubusercontent.com")

/** Opens an address on GitHub, following redirects only within it. */
fun openGitHub(address: String): InputStream {
    var url = URL(address)
    repeat(5) {
        if (!isGitHub(url)) throw IOException("Not an address on GitHub")
        val connection = url.openConnection() as HttpURLConnection
        connection.instanceFollowRedirects = false
        connection.connectTimeout = 20_000
        connection.readTimeout = 20_000
        connection.setRequestProperty("User-Agent", "zrust") // Android's own names the model of the phone
        val code = connection.responseCode
        if (code == 200) return connection.inputStream
        val next = connection.getHeaderField("Location")
        connection.disconnect()
        if (code == 404) throw FileNotFoundException()
        if (code !in 300..399 || next == null) throw IOException("GitHub answered $code")
        url = URL(url, next)
    }
    throw IOException("Too many redirects")
}

/** The network and Android's installer, for `UpdateState`. */
class Updater(private val context: Context) {
    private val installer = context.packageManager.packageInstaller
    val version = context.packageManager.getPackageInfo(context.packageName, 0).versionName.orEmpty()

    fun allowed() = context.packageManager.canRequestPackageInstalls()

    /** Android keeps the downloaded file in its session, so this deletes what an ended process left. */
    fun clear() = installer.mySessions.forEach {
        try {
            installer.abandonSession(it.sessionId)
        } catch (_: SecurityException) {
            // It ended in the meantime.
        }
    }

    /** Null if there is no release yet. */
    suspend fun latest(): Release? = withContext(Dispatchers.IO) {
        try {
            readRelease(openUpdate(context, LATEST_RELEASE).use { it.readBytes().decodeToString() })
        } catch (_: FileNotFoundException) {
            null
        }
    }

    /**
     * Downloads the APK into an install session and hands it to Android, which then asks the user.
     * If it fails or is cancelled, the session and its file are deleted.
     */
    suspend fun install(release: Release, onStart: (Int) -> Unit, onPercent: (Int) -> Unit) = withContext(Dispatchers.IO) {
        clear()
        val params = SessionParams(SessionParams.MODE_FULL_INSTALL)
        params.setAppPackageName(context.packageName) // Android refuses any other app
        params.setSize(release.size)
        val id = installer.createSession(params)
        onStart(id)
        try {
            installer.openSession(id).use { session ->
                val digest = MessageDigest.getInstance("SHA-256")
                openUpdate(context, release.url).use { from ->
                    session.openWrite(APK, 0, release.size).use { to ->
                        val buffer = ByteArray(64 * 1024)
                        var done = 0L
                        while (true) {
                            val count = from.read(buffer)
                            currentCoroutineContext().ensureActive()
                            if (count < 0) break
                            done += count
                            if (done > release.size) throw IOException("Larger than announced")
                            digest.update(buffer, 0, count)
                            to.write(buffer, 0, count)
                            onPercent((done * 100 / release.size).toInt())
                        }
                        session.fsync(to)
                    }
                }
                val sha256 = digest.digest().joinToString("") { "%02x".format(it) }
                if (!sha256.equals(release.sha256, ignoreCase = true)) throw IOException("Wrong checksum")
                currentCoroutineContext().ensureActive()
                // Android adds its answer to the intent, so it must be mutable.
                val mutable = if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0
                val result = Intent(context, InstallResult::class.java)
                session.commit(
                    PendingIntent.getBroadcast(context, id, result, PendingIntent.FLAG_UPDATE_CURRENT or mutable).intentSender,
                )
            }
        } catch (e: Throwable) {
            installer.abandonSession(id)
            throw e
        }
    }
}

/** Android's answers about an install. */
class InstallResult : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        // After an update this is a new process, which must not start the core for it.
        if (intent.getIntExtra(PackageInstaller.EXTRA_STATUS, 0) == PackageInstaller.STATUS_SUCCESS) return
        (context.applicationContext as ZrustApp).state.update.onResult(intent)
    }
}

/** Updating zrust from its releases on GitHub. Nothing here happens before the user taps a button. */
class UpdateState(private val updater: Updater?) {
    /** A newer version than the installed one. */
    var release by mutableStateOf<Release?>(null)
        private set
    var checking by mutableStateOf(false)
        private set
    var downloading by mutableStateOf(false)
        private set
    var percent by mutableIntStateOf(0)
        private set

    /** Android's question to the user. The screen shows it and sets this to null. */
    var question by mutableStateOf<Intent?>(null)

    @get:StringRes
    var note by mutableStateOf<Int?>(null)
        private set
    var noteIsError by mutableStateOf(false)
        private set

    /** Android's own words about why it did not install. */
    var detail by mutableStateOf("")
        private set
    val version get() = updater?.version.orEmpty()

    private val scope = CoroutineScope(Dispatchers.Main)
    private var job: Job? = null
    private var session = 0

    private fun say(text: Int?, isError: Boolean = false, detail: String = "") {
        note = text
        noteIsError = isError
        this.detail = detail
    }

    fun check() {
        if (updater == null || checking || downloading) return
        checking = true
        release = null
        say(null)
        scope.launch {
            try {
                val latest = updater.latest()
                when {
                    latest == null -> say(R.string.no_release)
                    isNewer(latest.version, updater.version) -> release = latest
                    else -> say(R.string.up_to_date)
                }
            } catch (_: Exception) {
                say(R.string.check_failed, isError = true)
            }
            checking = false
        }
    }

    /** `false` if the user must first allow it in the phone's settings. */
    fun install(): Boolean {
        val release = release
        if (updater == null || release == null || downloading) return true
        if (!updater.allowed()) {
            say(R.string.allow_install)
            return false
        }
        downloading = true
        percent = 0
        question = null
        say(null)
        job = scope.launch {
            try {
                updater.install(release, { session = it }, { percent = it })
            } catch (_: Exception) {
                ensureActive() // cancelled: `cancel` has said so
                say(R.string.download_failed, isError = true)
            }
            downloading = false
        }
        return true
    }

    fun cancel() {
        job?.cancel()
        session = 0
        downloading = false
        say(R.string.download_cancelled)
    }

    fun onResult(intent: Intent) {
        // An earlier session also reports that it was deleted.
        if (intent.getIntExtra(PackageInstaller.EXTRA_SESSION_ID, 0) != session) return
        when (intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)) {
            PackageInstaller.STATUS_PENDING_USER_ACTION -> {
                question = IntentCompat.getParcelableExtra(intent, Intent.EXTRA_INTENT, Intent::class.java)
                say(R.string.confirm_install)
            }
            PackageInstaller.STATUS_FAILURE_ABORTED -> say(R.string.not_installed)
            PackageInstaller.STATUS_FAILURE_CONFLICT -> say(R.string.other_key, isError = true)
            else -> say(
                R.string.install_failed, isError = true,
                intent.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE).orEmpty(),
            )
        }
    }
}

/** The part of the settings about the version. */
@Composable
fun UpdateSettings(update: UpdateState) {
    val context = LocalContext.current
    val colors = MaterialTheme.colorScheme
    LaunchedEffect(update.question) {
        update.question?.let(context::startActivity)
        update.question = null
    }
    Text(stringResource(R.string.version, update.version))
    Text(stringResource(R.string.update_note), color = colors.onSurfaceVariant)
    WideButton(
        stringResource(if (update.checking) R.string.checking else R.string.check_updates),
        update::check,
        enabled = !update.checking && !update.downloading,
    )
    val release = update.release
    if (release == null) {
        UpdateNote(update)
    } else {
        Text(stringResource(R.string.new_version, release.version), Modifier.semantics { liveRegion = LiveRegionMode.Polite })
        if (release.notes.isNotEmpty()) SelectionContainer { Text(release.notes) }
        if (update.downloading) {
            Text(stringResource(R.string.downloading, update.percent))
            WideButton(stringResource(R.string.cancel), update::cancel)
        } else {
            UpdateNote(update) // above the button, because below it can be off the screen
            WideButton(
                stringResource(R.string.download_update, release.size / 1e6),
                {
                    if (!update.install()) {
                        context.startActivity(
                            Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, "package:${context.packageName}".toUri()),
                        )
                    }
                },
                primary = true,
            )
        }
    }
}

/** How the last tap ended. */
@Composable
private fun UpdateNote(update: UpdateState) {
    val note = update.note ?: return
    val colors = MaterialTheme.colorScheme
    Text(
        listOf(stringResource(note), update.detail).filter(String::isNotEmpty).joinToString("\n"),
        Modifier.semantics { liveRegion = LiveRegionMode.Polite },
        color = if (update.noteIsError) colors.error else colors.onSurfaceVariant,
    )
}
