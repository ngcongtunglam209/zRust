package app.zrust.unofficial

import android.app.Activity
import android.content.BroadcastReceiver
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.ServiceConnection
import android.os.Bundle
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.Message
import android.os.Messenger
import android.os.RemoteException
import android.util.Base64
import android.util.Log
import androidx.core.content.edit
import androidx.core.os.bundleOf
import java.io.FileNotFoundException
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL
import java.security.SecureRandom
import java.util.concurrent.CompletableFuture
import java.util.concurrent.Executors
import org.json.JSONException
import org.json.JSONObject

// Zalo's own Firebase project, as named in its APK. Without Google's libraries, which are not free software.
private const val PROJECT = "zalo-4ff16"
private const val SENDER = "181370460807"
private const val APP_ID = "1:181370460807:android:b620eaa00eaf2d72"
private const val PLAY_SERVICES = "com.google.android.gms"
private const val SDK = "a:18.0.0"
private const val TAG = "zrust"
private const val CALL = "402"
private val TOKEN = Regex("[\\w-]{10,}:[\\w-]{50,}")

/** In order, so that turning notifications off and on again cannot end with the address of before. */
private val turns = Executors.newSingleThreadExecutor()

private fun saved(context: Context) = context.getSharedPreferences("push", Context.MODE_PRIVATE)

/** Gets the address where Firebase reaches this phone, or null. `onEnd` runs on any thread. */
fun askForPushes(context: Context, onEnd: (String?) -> Unit) = turns.execute {
    val saved = saved(context)
    // shortcut: kept until notifications are turned off; ask again if Google is seen to replace it.
    val kept = saved.getString("fcm", null)?.takeIf(TOKEN::matches)
    // 0.2.0 kept no "refresh", and without it the address cannot be deleted.
    if (kept != null && saved.contains("refresh")) return@execute onEnd(kept)
    if (BuildConfig.FIREBASE_KEY.isEmpty()) {
        Log.w(TAG, "This build has no Firebase key, so nothing wakes it")
        return@execute onEnd(null)
    }
    onEnd(
        try {
            val random = ByteArray(17).also(SecureRandom()::nextBytes)
            random[0] = (random[0].toInt() and 0x0f or 0x70).toByte() // marks an ID of this kind
            val id = Base64.encodeToString(random, Base64.URL_SAFE or Base64.NO_WRAP or Base64.NO_PADDING).take(22)
            val request = mapOf("fid" to id, "appId" to APP_ID, "authVersion" to "FIS_v2", "sdkVersion" to SDK)
            val answer = firebase("installations", JSONObject(request))
            val fid = answer.getString("fid")
            val token = askPlayServices(context, fid, answer.getJSONObject("authToken").getString("token"))
                ?.getString("registration_id")?.takeIf(TOKEN::matches)
            if (token != null) {
                saved.edit {
                    putString("fcm", token)
                    putString("fid", fid)
                    putString("refresh", answer.getString("refreshToken"))
                }
            }
            token
        } catch (error: IOException) {
            Log.w(TAG, "Firebase did not register this phone: $error")
            null
        } catch (error: JSONException) {
            Log.w(TAG, "Firebase sent an unreadable answer")
            null
        },
    )
}

/**
 * Takes the address back from Zalo and from Google, so that nothing can come even if Zalo goes on sending.
 * What is saved stays until Google has confirmed it, and without it there is nothing to stop.
 */
fun stopPushes(context: Context, tellZalo: () -> Unit) = turns.execute {
    val saved = saved(context)
    if (!saved.contains("fcm")) return@execute
    tellZalo()
    val fid = saved.getString("fid", null)
    val refresh = saved.getString("refresh", null)
    val deleted = try {
        if (fid == null || refresh == null) {
            true // an address of 0.2.0, which only Zalo can be told about
        } else {
            val installation = JSONObject(mapOf("installation" to JSONObject(mapOf("sdkVersion" to SDK))))
            val auth = firebase("installations/$fid/authTokens:generate", installation, refresh).getString("token")
            val answer = askPlayServices(context, fid, auth, delete = true)
            answer != null && (answer.containsKey("registration_id") || answer.containsKey("unregistered"))
        }
    } catch (_: FileNotFoundException) {
        true // Google no longer knows it
    } catch (error: IOException) {
        Log.w(TAG, "Firebase did not answer: $error")
        false
    } catch (_: JSONException) {
        Log.w(TAG, "Firebase sent an unreadable answer")
        false
    }
    Log.i(TAG, "The address for pushes is deleted: $deleted")
    if (deleted) saved.edit { clear() }
}

/** Throws `FileNotFoundException` if Google does not know the installation that `refresh` belongs to. */
private fun firebase(path: String, request: JSONObject, refresh: String? = null): JSONObject {
    val url = URL("https://firebaseinstallations.googleapis.com/v1/projects/$PROJECT/$path")
    val connection = url.openConnection() as HttpURLConnection
    connection.connectTimeout = 20_000
    connection.readTimeout = 20_000
    connection.doOutput = true
    connection.setRequestProperty("User-Agent", "zrust") // Android's own names the model of the phone
    connection.setRequestProperty("Content-Type", "application/json")
    connection.setRequestProperty("x-goog-api-key", BuildConfig.FIREBASE_KEY)
    if (refresh != null) connection.setRequestProperty("Authorization", "FIS_v2 $refresh")
    connection.outputStream.use { it.write(request.toString().toByteArray()) }
    val code = connection.responseCode
    if (refresh != null && (code == 401 || code == 404)) throw FileNotFoundException("HTTP $code")
    if (code != 200) throw IOException("HTTP $code")
    return JSONObject(connection.inputStream.use { it.readBytes().decodeToString() })
}

/** The way Google's own library asks since 2017. Older ones get no token. Waits for the answer, so not on the main thread. */
private fun askPlayServices(context: Context, id: String, auth: String, delete: Boolean = false): Bundle? {
    val main = Handler(Looper.getMainLooper())
    val result = CompletableFuture<Bundle?>()
    var connection: ServiceConnection? = null
    fun end(answer: Bundle?) {
        val open = connection ?: return // ended before
        connection = null
        context.unbindService(open)
        result.complete(answer)
    }
    val answers = Messenger(Handler(Looper.getMainLooper()) { message ->
        val answer = message.data.getBundle("data")
        val token = answer?.getString("registration_id")
        Log.i(TAG, "Play services answered: delete=$delete, token=${token?.length}, error=${answer?.getString("error")}, unsupported=${message.data.getBoolean("unsupported")}")
        end(answer)
        true
    })
    val request = bundleOf(
        "scope" to "*",
        "sender" to SENDER,
        "subtype" to SENDER,
        "gmp_app_id" to APP_ID,
        "appid" to id,
        "Goog-Firebase-Installations-Auth" to auth,
        "cliv" to "fcm-25.1.3",
    )
    if (delete) request.putString("delete", "1")
    val ask = object : ServiceConnection {
        override fun onServiceConnected(name: ComponentName, service: IBinder) {
            val message = Message.obtain(null, 1, 1, 0) // a request that wants an answer, and its number
            message.replyTo = answers
            message.data = bundleOf("oneWay" to false, "pkg" to context.packageName, "data" to request)
            try {
                Messenger(service).send(message)
            } catch (_: RemoteException) {
                end(null)
            }
        }

        override fun onServiceDisconnected(name: ComponentName) = end(null)
    }
    main.post {
        connection = ask
        val service = Intent("com.google.android.c2dm.intent.REGISTER").setPackage(PLAY_SERVICES)
        if (!context.bindService(service, ask, Context.BIND_AUTO_CREATE)) end(null)
    }
    main.postDelayed({
        if (connection != null) Log.w(TAG, "Play services did not answer")
        end(null)
    }, 30_000)
    return result.get()
}

/** Only Play services may send to it. */
class PushReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (isOrderedBroadcast) resultCode = Activity.RESULT_OK // or Play services count it as not delivered
        val content = intent.getStringExtra("content")
        val command = intent.getStringExtra("cmd")
        val priority = intent.getStringExtra("google.delivered_priority")
        Log.i(TAG, "Push: command=$command, priority=$priority, content=${content?.length}")
        val app = context.applicationContext as ZrustApp
        if (content == null || !app.notifier.on) return
        val state = app.state // starts the core if this is a new process
        if (state.account == null) return
        @Suppress("DEPRECATION") // a number or its text
        val sentAt = intent.extras?.get("google.sent_time")?.toString()?.toLongOrNull()
        state.notify.pushed(sentAt ?: System.currentTimeMillis())
        // A call rings for up to a minute.
        app.notifier.connectFor(if (command == CALL) 65_000 else 10_000)
        state.core.takePush(content)
    }
}
