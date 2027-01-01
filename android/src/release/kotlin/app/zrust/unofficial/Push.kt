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
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL
import java.security.SecureRandom
import kotlin.concurrent.thread
import org.json.JSONException
import org.json.JSONObject

// Zalo's own Firebase project, as named in its APK. Without Google's libraries, which are not free software.
private const val PROJECT = "zalo-4ff16"
private const val SENDER = "181370460807"
private const val APP_ID = "1:181370460807:android:b620eaa00eaf2d72"
private const val PLAY_SERVICES = "com.google.android.gms"
private const val TAG = "zrust"
private const val CALL = "402"
private val TOKEN = Regex("[\\w-]{10,}:[\\w-]{50,}")

/** Gets the address where Firebase reaches this phone, or null. `onEnd` runs on any thread. */
fun askForPushes(context: Context, onEnd: (String?) -> Unit) {
    val saved = context.getSharedPreferences("push", Context.MODE_PRIVATE)
    // shortcut: kept until the app's data is deleted; ask again if Google is seen to replace it.
    saved.getString("fcm", null)?.takeIf(TOKEN::matches)?.let { return onEnd(it) }
    if (BuildConfig.FIREBASE_KEY.isEmpty()) {
        Log.w(TAG, "This build has no Firebase key, so nothing wakes it")
        return onEnd(null)
    }
    thread {
        try {
            val (id, auth) = register()
            askPlayServices(context, id, auth) { token ->
                if (token != null) saved.edit { putString("fcm", token) }
                onEnd(token)
            }
        } catch (error: IOException) {
            Log.w(TAG, "Firebase did not register this phone: $error")
            onEnd(null)
        } catch (error: JSONException) {
            Log.w(TAG, "Firebase sent an unreadable answer")
            onEnd(null)
        }
    }
}

/** A new random ID in the Firebase project, and what proves it. */
private fun register(): Pair<String, String> {
    val random = ByteArray(17).also(SecureRandom()::nextBytes)
    random[0] = (random[0].toInt() and 0x0f or 0x70).toByte() // marks an ID of this kind
    val id = Base64.encodeToString(random, Base64.URL_SAFE or Base64.NO_WRAP or Base64.NO_PADDING).take(22)
    val url = URL("https://firebaseinstallations.googleapis.com/v1/projects/$PROJECT/installations")
    val connection = url.openConnection() as HttpURLConnection
    connection.connectTimeout = 20_000
    connection.readTimeout = 20_000
    connection.doOutput = true
    connection.setRequestProperty("User-Agent", "zrust") // Android's own names the model of the phone
    connection.setRequestProperty("Content-Type", "application/json")
    connection.setRequestProperty("x-goog-api-key", BuildConfig.FIREBASE_KEY)
    val request = JSONObject(mapOf("fid" to id, "appId" to APP_ID, "authVersion" to "FIS_v2", "sdkVersion" to "a:18.0.0"))
    connection.outputStream.use { it.write(request.toString().toByteArray()) }
    if (connection.responseCode != 200) throw IOException("HTTP ${connection.responseCode}")
    val answer = JSONObject(connection.inputStream.use { it.readBytes().decodeToString() })
    return answer.getString("fid") to answer.getJSONObject("authToken").getString("token")
}

/** The way Google's own library asks since 2017. Older ones get no token. */
private fun askPlayServices(context: Context, id: String, auth: String, onEnd: (String?) -> Unit) {
    val main = Handler(Looper.getMainLooper())
    var connection: ServiceConnection? = null
    fun end(token: String?) {
        val open = connection ?: return // ended before
        connection = null
        context.unbindService(open)
        onEnd(token)
    }
    val answers = Messenger(Handler(Looper.getMainLooper()) { message ->
        val answer = message.data.getBundle("data")
        val token = answer?.getString("registration_id")?.takeIf(TOKEN::matches)
        Log.i(TAG, "Play services answered: token=${token?.length}, error=${answer?.getString("error")}, unsupported=${message.data.getBoolean("unsupported")}")
        end(token)
        true
    })
    val request = Bundle().apply {
        putString("scope", "*")
        putString("sender", SENDER)
        putString("subtype", SENDER)
        putString("gmp_app_id", APP_ID)
        putString("appid", id)
        putString("Goog-Firebase-Installations-Auth", auth)
        putString("cliv", "fcm-25.1.3")
    }
    val ask = object : ServiceConnection {
        override fun onServiceConnected(name: ComponentName, service: IBinder) {
            val message = Message.obtain(null, 1, 1, 0) // a request that wants an answer, and its number
            message.replyTo = answers
            message.data = Bundle().apply {
                putBoolean("oneWay", false)
                putString("pkg", context.packageName)
                putBundle("data", request)
            }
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
