package io.github.otakuweber.chesspilot

import android.net.Uri
import android.os.SystemClock
import org.json.JSONObject
import java.net.URL
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean
import javax.net.ssl.HttpsURLConnection

internal object CloudIntelligence {
    private val owner = Executors.newSingleThreadExecutor()
    private val running = AtomicBoolean(false)

    fun poll() {
        val session = PilotRuntime.sessionId() ?: return
        if (!running.compareAndSet(false, true)) return
        val job = runCatching { PilotRuntime.commandFor(session, "tablebase_take")?.optJSONObject("job") }.getOrNull()
        if (job == null) {
            running.set(false)
            return
        }
        owner.execute {
            var status = 0
            var result: Any? = null
            val provider = job.optString("provider")
            val started = SystemClock.elapsedRealtime()
            var failure: String? = null
            try {
                val position = job.getString("fen")
                val endpoint = when (provider) {
                    "syzygy" -> Uri.parse("https://tablebase.lichess.ovh/standard").buildUpon()
                        .appendQueryParameter("fen", position)
                    "lichess_cloud" -> Uri.parse("https://lichess.org/api/cloud-eval").buildUpon()
                        .appendQueryParameter("fen", position).appendQueryParameter("multiPv", "1")
                    "chessdb" -> Uri.parse("https://www.chessdb.cn/cdb.php").buildUpon()
                        .appendQueryParameter("action", "querypv").appendQueryParameter("learn", "0")
                        .appendQueryParameter("board", position)
                    else -> error("Unknown analysis provider")
                }
                val url = endpoint.build()
                val connection = URL(url.toString()).openConnection() as HttpsURLConnection
                try {
                    val deadline = SystemClock.elapsedRealtime() + 1_900
                    connection.connectTimeout = 1_200
                    connection.readTimeout = 1_200
                    connection.instanceFollowRedirects = false
                    connection.setRequestProperty("Accept", if (provider == "chessdb") "text/plain, text/html" else "application/json")
                    connection.setRequestProperty("User-Agent", "PlyNova/2.0")
                    status = connection.responseCode
                    if (status == 200) {
                        connection.inputStream.use { stream ->
                            val output = java.io.ByteArrayOutputStream()
                            val buffer = ByteArray(4096)
                            var completed = false
                            while (output.size() <= 65_536) {
                                if (SystemClock.elapsedRealtime() >= deadline) break
                                val count = stream.read(buffer)
                                if (count < 0) {
                                    completed = true
                                    break
                                }
                                output.write(buffer, 0, count)
                            }
                            if (completed && output.size() <= 65_536 && SystemClock.elapsedRealtime() < deadline) {
                                val body = output.toString(Charsets.UTF_8.name())
                                result = if (provider == "chessdb") body else JSONObject(body)
                            } else {
                                failure = if (output.size() > 65_536) "oversized_response" else "deadline"
                            }
                        }
                    }
                } finally {
                    connection.disconnect()
                }
            } catch (error: Exception) {
                failure = error.javaClass.simpleName
            } finally {
                try {
                    PilotRuntime.commandFor(session, "tablebase_complete", JSONObject().put("token", job.getLong("token"))
                        .put("provider", provider).put("status", status).put("response", result)
                        .put("transport_failure", failure)
                        .put("transport_ms", SystemClock.elapsedRealtime() - started))
                } catch (error: Exception) {
                    android.util.Log.w("PlyNova", "Cloud completion failed: ${error.javaClass.simpleName}")
                } finally {
                    running.set(false)
                }
            }
        }
    }
}
